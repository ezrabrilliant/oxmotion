//! Share capacity for intermediate filter passes among all workers on a GPU.

use std::sync::{Condvar, Mutex, PoisonError};

use oxmotion_core::{DisplayItem, DisplayList, Filter, Layer};

// A measured safety margin, in blur equivalents, not a device limit. On an
// M5, 5 concurrent frames of 200 shadows and 20 blurs exhausted Metal's command
// buffers. On Iris Xe, 6 frames of 100 drop shadows also lost the device.
// Drop shadows cost more passes than a blur. Count soft box shadows too,
// since even their image path contributes texture uploads.
const CAPACITY: usize = 768;

fn cost(list: &DisplayList) -> usize {
    let mut total = 0;
    for item in &list.items {
        total += match item {
            DisplayItem::Push {
                layer: Layer::Filter(Filter::DropShadow { .. }),
                ..
            } => 3,
            DisplayItem::Push {
                layer: Layer::Filter(Filter::Blur { .. }),
                ..
            } => 1,
            DisplayItem::Shadow { std_dev, .. } if *std_dev > 0.0 => 1,
            _ => 0,
        };
        if total > CAPACITY {
            break;
        }
    }
    total
}

#[derive(Debug, Default)]
pub(super) struct Filters {
    used: Mutex<usize>,
    ready: Condvar,
}

pub(super) struct Permit<'a> {
    filters: &'a Filters,
    cost: usize,
}

impl Filters {
    /// A frame that cannot fit even on its own must use the CPU. Make that
    /// choice independently of the order in which workers reach this point.
    pub fn acquire(&self, list: &DisplayList) -> Option<Permit<'_>> {
        let cost = cost(list);
        if cost > CAPACITY {
            return None;
        }
        if cost > 0 {
            let used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
            let mut used = self
                .ready
                .wait_while(used, |n| *n + cost > CAPACITY)
                .unwrap_or_else(PoisonError::into_inner);
            *used += cost;
        }
        Some(Permit {
            filters: self,
            cost,
        })
    }
}

impl Permit<'_> {
    pub fn has_filters(&self) -> bool {
        self.cost != 0
    }
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        if self.cost != 0 {
            *self
                .filters
                .used
                .lock()
                .unwrap_or_else(PoisonError::into_inner) -= self.cost;
            self.filters.ready.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxmotion_core::{Color, Transform};

    fn shadows(n: usize) -> DisplayList {
        let item = DisplayItem::Push {
            layer: Layer::Filter(Filter::DropShadow {
                x: 0.0,
                y: 8.0,
                std_dev: 24.0,
                color: Color::BLACK,
            }),
            transform: Transform::IDENTITY,
        };
        DisplayList {
            width: 16,
            height: 16,
            items: vec![item; n],
        }
    }

    #[test]
    fn only_oversized_frames_leave_the_gpu() {
        let filters = Filters::default();
        let full = filters.acquire(&shadows(CAPACITY / 3)).unwrap();
        assert!(full.has_filters());
        assert!(!filters.acquire(&shadows(0)).unwrap().has_filters());
        assert!(filters.acquire(&shadows(600)).is_none());
        drop(full);
        let _a = filters.acquire(&shadows(100)).unwrap();
        let _b = filters.acquire(&shadows(100)).unwrap();
        assert_eq!(*filters.used.lock().unwrap(), 600);
    }

    #[test]
    fn workers_share_capacity_and_return_it_after_drawing() {
        let filters = Filters::default();
        std::thread::scope(|scope| {
            for _ in 0..6 {
                scope.spawn(|| {
                    let list = shadows(100);
                    for _ in 0..20 {
                        let _permit = filters.acquire(&list).unwrap();
                        std::thread::yield_now();
                        assert!(*filters.used.lock().unwrap() <= CAPACITY);
                    }
                });
            }
        });
        assert_eq!(*filters.used.lock().unwrap(), 0);
    }
}
