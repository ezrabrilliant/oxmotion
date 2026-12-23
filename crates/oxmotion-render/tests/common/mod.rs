use std::sync::OnceLock;

use oxmotion_render::{Driver, Gpu};

/// The GPU to test too, if `OXMOTION_GPU` is `hardware` or `software`.
pub fn gpu() -> Option<Gpu> {
    static GPU: OnceLock<Option<Gpu>> = OnceLock::new();
    let open = || {
        let driver = Driver::from_env().unwrap();
        driver.map(|driver| Gpu::open(driver).unwrap())
    };
    GPU.get_or_init(open).clone()
}
