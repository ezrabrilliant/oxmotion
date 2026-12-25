use std::panic::{AssertUnwindSafe, catch_unwind};
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use vello_common::pixmap::Pixmap;

use super::PATIENCE;
use crate::RasterError;

/// The widest texture vello_gpu 0.5 can use, whatever the GPU allows.
const MAX_TEXTURE_SIDE: u32 = 65_408;

/// How much larger than a frame a texture can be, so that blurs have room beyond the frame.
/// It is the same on the CPU.
const FILTER_ROOM: u32 = 408;

/// Held while a GPU is opened.
///
/// Some versions of the Vulkan loader, among them 1.4.313, unload drivers without a GPU when
/// the GPUs are listed. If another thread looks up a device at that moment, for example because
/// it opens one too, the process crashes.
static OPENING: Mutex<()> = Mutex::new(());

/// Which kind of graphics driver to draw with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Driver {
    /// The driver of a real GPU.
    #[default]
    Hardware,
    /// One that draws on the processor, such as WARP on Windows and lavapipe on Linux. It is
    /// slower than `CpuRasterizer`, but it runs the code for GPUs, so it is good for tests.
    Software,
}

impl Driver {
    /// The driver that the environment variable `OXMOTION_GPU` names, if it is set and not
    /// empty. Tests use it to run on machines without a GPU.
    pub fn from_env() -> Result<Option<Self>, GpuError> {
        match std::env::var_os("OXMOTION_GPU") {
            Some(name) if !name.is_empty() => name.to_string_lossy().parse().map(Some),
            _ => Ok(None),
        }
    }
}

impl FromStr for Driver {
    type Err = GpuError;

    fn from_str(name: &str) -> Result<Self, GpuError> {
        match name {
            "hardware" => Ok(Driver::Hardware),
            "software" => Ok(Driver::Software),
            _ => Err(GpuError::Driver(name.to_string())),
        }
    }
}

/// Why there is no GPU to draw on.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GpuError {
    #[error("OXMOTION_GPU must be hardware or software (got {0:?})")]
    Driver(String),

    /// With the interface that `WGPU_BACKEND` asks for, if it is set.
    #[error(
        "found no GPU with a driver for Vulkan, DirectX 12 or Metal{}",
        .0.as_ref().map(|name| format!(" (WGPU_BACKEND is set to {name:?})")).unwrap_or_default()
    )]
    Missing(Option<String>),

    /// `Driver::Hardware` was asked for.
    #[error("the only graphics driver on this machine is {0}, which draws on the processor")]
    OnlySoftware(String),

    #[error("can't use {gpu}: {reason}")]
    Device { gpu: String, reason: String },
}

/// A GPU that is ready to draw. Clones share it.
#[derive(Debug, Clone)]
pub struct Gpu {
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    name: Arc<str>,
    pub(super) filters: Arc<super::filters::Filters>,
    pub(super) cpu_frames: Arc<AtomicUsize>,
    /// What went wrong first outside of a call. Nothing works after that.
    failure: Arc<OnceLock<Failure>>,
    /// Held while a renderer is created with DirectX 12, `None` with other interfaces.
    ///
    /// wgpu keeps the shaders that it compiled and shares them between threads. But the objects
    /// from Microsoft's compiler (`d3dcompiler_47.dll`) don't count their users in a way that
    /// several threads can rely on. Now and then, one was freed while it was still in use, and
    /// the process crashed.
    creating: Option<Arc<Mutex<()>>>,
    /// The textures of pictures that several frames use, as long as the pictures exist.
    textures: Arc<Mutex<Vec<SharedTexture>>>,
}

/// A picture and its texture on the GPU.
type SharedTexture = (Weak<Pixmap>, wgpu::TextureView);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Failure {
    Memory,
    /// The GPU is gone, for example because its driver restarted.
    Lost(String),
    /// It took too long for a frame.
    Slow,
    /// An error of wgpu. If the GPU is gone, it can be about anything that was in use.
    Other(String),
}

impl From<wgpu::Error> for Failure {
    fn from(error: wgpu::Error) -> Self {
        match error {
            wgpu::Error::OutOfMemory { .. } => Failure::Memory,
            _ => Failure::Other(reason(&error.to_string())),
        }
    }
}

/// What went wrong, in one line. wgpu's messages have several.
fn reason(message: &str) -> String {
    let lines = message.lines().map(str::trim);
    let lines: Vec<&str> = lines.filter(|line| !line.is_empty()).collect();
    lines.join(" ")
}

impl Gpu {
    /// Opens a graphics card if there is one, or else the GPU inside the processor.
    /// `WGPU_BACKEND` can name the interface to use, for example `vulkan` or `dx12`.
    pub fn open(driver: Driver) -> Result<Self, GpuError> {
        let _opening = OPENING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::PRIMARY.with_env();
        // In debug builds, wgpu gives everything a name for debuggers. With Vulkan, each name
        // looks up the device, so drawing could crash while another GPU is opened.
        descriptor.flags.remove(wgpu::InstanceFlags::DEBUG);
        let options = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: driver == Driver::Software,
            ..Default::default()
        };
        let instance = wgpu::Instance::new(descriptor);
        // wgpu's error only lists what it was built with.
        let adapter = pollster::block_on(instance.request_adapter(&options)).map_err(|_| {
            let backend = std::env::var_os("WGPU_BACKEND");
            GpuError::Missing(backend.map(|name| name.to_string_lossy().into_owned()))
        })?;
        let info = adapter.get_info();
        if driver == Driver::Hardware && info.device_type == wgpu::DeviceType::Cpu {
            return Err(GpuError::OnlySoftware(info.name));
        }
        let name = format!("{} ({:?})", info.name, info.backend);
        let descriptor = wgpu::DeviceDescriptor {
            label: Some("oxmotion"),
            // The defaults allow textures of 8192 pixels only.
            required_limits: adapter.limits(),
            ..Default::default()
        };
        let (device, queue) =
            pollster::block_on(adapter.request_device(&descriptor)).map_err(|error| {
                GpuError::Device {
                    gpu: name.clone(),
                    reason: reason(&error.to_string()),
                }
            })?;

        let failure = Arc::new(OnceLock::new());
        let first = failure.clone();
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            let _ = first.set(error.into());
        }));
        let first = failure.clone();
        device.set_device_lost_callback(move |kind, message| {
            let detail = if kind == wgpu::DeviceLostReason::Destroyed {
                String::new()
            } else {
                reason(&message)
            };
            let _ = first.set(Failure::Lost(detail));
        });
        let creating = (info.backend == wgpu::Backend::Dx12).then(Arc::default);
        Ok(Gpu {
            creating,
            device,
            queue,
            name: name.into(),
            failure,
            textures: Arc::default(),
            filters: Arc::default(),
            cpu_frames: Arc::default(),
        })
    }

    /// Waits until no other thread creates a renderer, if that is necessary.
    pub(super) fn turn_to_create(&self) -> Option<MutexGuard<'_, ()>> {
        let creating = self.creating.as_ref()?;
        Some(creating.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Its name and the interface it is used through, such as
    /// `NVIDIA GeForce RTX 4070 SUPER (Vulkan)`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Frames that exceeded the filter budget and were drawn on the CPU, across all workers.
    pub fn cpu_frames(&self) -> usize {
        self.cpu_frames.load(Ordering::Relaxed)
    }

    /// The widest and highest texture that can be used.
    pub(super) fn max_texture_side(&self) -> u32 {
        let limit = self.device.limits().max_texture_dimension_2d;
        limit.min(MAX_TEXTURE_SIDE)
    }

    /// The longest side a frame can have.
    pub(crate) fn largest_frame_side(&self) -> u32 {
        self.max_texture_side() - FILTER_ROOM
    }

    /// The texture of a picture, which `upload` makes if there is none yet.
    pub(super) fn shared_texture(
        &self,
        picture: &Arc<Pixmap>,
        upload: impl FnOnce(&Gpu, &Pixmap) -> wgpu::TextureView,
    ) -> wgpu::TextureView {
        // Other threads wait for the upload, because they probably want the same picture.
        let mut textures = self.textures.lock().unwrap_or_else(PoisonError::into_inner);
        textures.retain(|(picture, _)| picture.strong_count() > 0);
        let found = textures
            .iter()
            .find(|(other, _)| std::ptr::eq(other.as_ptr(), Arc::as_ptr(picture)));
        if let Some((_, texture)) = found {
            return texture.clone();
        }
        let texture = upload(self, picture);
        textures.push((Arc::downgrade(picture), texture.clone()));
        texture
    }

    /// An error if something went wrong on any thread that uses this GPU.
    pub(super) fn check(&self) -> Result<(), RasterError> {
        let reason = match self.failure.get() {
            None => return Ok(()),
            Some(Failure::Memory) => {
                return Err(RasterError::GpuMemory {
                    gpu: self.name.to_string(),
                });
            }
            Some(Failure::Slow) => format!(
                "it didn't draw a frame within {} seconds",
                PATIENCE.as_secs()
            ),
            Some(Failure::Other(reason)) if !self.is_lost() => reason.clone(),
            Some(Failure::Lost(detail)) if !detail.is_empty() => detail.clone(),
            Some(Failure::Lost(_) | Failure::Other(_)) => "it stopped working".to_string(),
        };
        Err(self.failed(reason))
    }

    /// Makes sure that `check` knows if the GPU is gone. Call it when drawing went wrong.
    pub(super) fn find_failure(&self) {
        if self.is_lost() {
            let _ = self.failure.set(Failure::Lost(String::new()));
        }
    }

    /// Whether the GPU is gone.
    ///
    /// wgpu only says so once nothing is being drawn any more, also for other threads, which
    /// can take seconds. But from the start, it gives out no memory, without an error.
    fn is_lost(&self) -> bool {
        let probe = || {
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: wgpu::MAP_ALIGNMENT,
                usage: wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: true,
            });
            buffer.slice(..).get_mapped_range_mut().is_ok()
        };
        !catch_unwind(AssertUnwindSafe(probe)).unwrap_or(false)
    }

    /// The error for a GPU that takes too long. Nobody waits for it again.
    pub(super) fn give_up(&self) -> RasterError {
        let _ = self.failure.set(Failure::Slow);
        // Something else may have gone wrong before.
        self.check().expect_err("there is a failure")
    }

    pub(super) fn failed(&self, reason: String) -> RasterError {
        RasterError::Gpu {
            gpu: self.name.to_string(),
            reason,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::gpu;

    #[test]
    #[ignore = "needs OXMOTION_GPU"]
    fn textures_are_shared_as_long_as_their_picture_exists() {
        let Some(gpu) = gpu() else { return };
        let mut uploads = 0;
        let mut texture = |picture: &Arc<Pixmap>| {
            gpu.shared_texture(picture, |gpu, _| {
                uploads += 1;
                let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d::default(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                texture.create_view(&wgpu::TextureViewDescriptor::default())
            })
        };
        let [first, second] = [(); 2].map(|()| Arc::new(Pixmap::new(1, 1)));
        assert_eq!(texture(&first), texture(&first));
        assert_ne!(texture(&first), texture(&second));
        let old = Arc::downgrade(&first);
        drop(first);
        texture(&second);
        assert_eq!(uploads, 2);
        // Other tests share this GPU.
        let textures = gpu.textures.lock().unwrap();
        assert!(!textures.iter().any(|(picture, _)| picture.ptr_eq(&old)));
    }

    #[test]
    fn errors_are_one_line() {
        let source = || Box::<dyn std::error::Error + Send + Sync>::from("source");
        let validation = |description: &str| wgpu::Error::Validation {
            source: source(),
            description: description.to_string(),
        };
        let other = "Validation Error\n\nCaused by:\n  Buffer is too large\n";
        for (error, expected) in [
            (
                wgpu::Error::OutOfMemory { source: source() },
                Failure::Memory,
            ),
            (
                validation(other),
                Failure::Other("Validation Error Caused by: Buffer is too large".into()),
            ),
        ] {
            assert_eq!(Failure::from(error), expected);
        }
    }
}
