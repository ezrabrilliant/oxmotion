use std::str::FromStr;
use std::sync::{Arc, OnceLock};

use crate::RasterError;

/// The widest texture vello_gpu 0.5 can use, whatever the GPU allows.
const MAX_TEXTURE_SIDE: u32 = 65_408;

/// How much larger than a frame a texture can be, so that blurs have room beyond the frame.
/// It is the same on the CPU.
const FILTER_ROOM: u32 = 408;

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
    /// The driver that the environment variable `OXMOTION_GPU` names, if it is set. Tests
    /// use it to run on machines without a GPU.
    pub fn from_env() -> Result<Option<Self>, GpuError> {
        match std::env::var_os("OXMOTION_GPU") {
            Some(name) => name.to_string_lossy().parse().map(Some),
            None => Ok(None),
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

    #[error("oxmotion found no GPU that it can use ({0})")]
    Missing(String),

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
    /// What went wrong first outside of a call. Nothing works after that.
    failure: Arc<OnceLock<String>>,
}

impl Gpu {
    /// Opens the fastest GPU. `WGPU_BACKEND` can name the interface to use, for example
    /// `vulkan` or `dx12`.
    pub fn open(driver: Driver) -> Result<Self, GpuError> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::PRIMARY.with_env();
        let options = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: driver == Driver::Software,
            ..Default::default()
        };
        let instance = wgpu::Instance::new(descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&options))
            .map_err(|error| GpuError::Missing(error.to_string()))?;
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
                    reason: error.to_string(),
                }
            })?;

        let failure = Arc::new(OnceLock::new());
        let first = failure.clone();
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            let _ = first.set(match error {
                wgpu::Error::OutOfMemory { .. } => {
                    "it ran out of memory; rendering fewer frames at once needs less".to_string()
                }
                _ => error.to_string(),
            });
        }));
        let first = failure.clone();
        device.set_device_lost_callback(move |_, message| {
            let _ = first.set(match message.as_str() {
                "" => "it stopped working".to_string(),
                message => format!("it stopped working: {message}"),
            });
        });
        Ok(Gpu {
            device,
            queue,
            name: name.into(),
            failure,
        })
    }

    /// Its name and the interface it is used through, such as
    /// `NVIDIA GeForce RTX 4070 SUPER (Vulkan)`.
    pub fn name(&self) -> &str {
        &self.name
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

    /// An error if something went wrong on any thread that uses this GPU.
    pub(super) fn check(&self) -> Result<(), RasterError> {
        match self.failure.get() {
            Some(reason) => Err(self.failed(reason.clone())),
            None => Ok(()),
        }
    }

    pub(super) fn failed(&self, reason: String) -> RasterError {
        RasterError::Gpu {
            gpu: self.name.to_string(),
            reason,
        }
    }
}
