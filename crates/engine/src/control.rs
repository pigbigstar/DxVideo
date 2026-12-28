use std::sync::{Arc, Condvar, Mutex};

use crate::error::{EngineError, EngineResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlState {
    Running,
    Paused,
    Cancelled,
}

struct Inner {
    state: Mutex<ControlState>,
    cv: Condvar,
}

/// 跨线程的暂停/继续/取消开关；可克隆。
///
/// 粒度是帧边界：暂停或取消最迟在当前帧推理完成后生效（通常 1 秒内）。
#[derive(Clone)]
pub struct Control {
    inner: Arc<Inner>,
}

impl Default for Control {
    fn default() -> Self {
        Self::new()
    }
}

impl Control {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Inner {
                state: Mutex::new(ControlState::Running),
                cv: Condvar::new(),
            }),
        }
    }

    pub fn state(&self) -> ControlState {
        *self.inner.state.lock().unwrap()
    }

    pub fn pause(&self) {
        let mut g = self.inner.state.lock().unwrap();
        if *g == ControlState::Running {
            *g = ControlState::Paused;
        }
    }

    pub fn resume(&self) {
        let mut g = self.inner.state.lock().unwrap();
        if *g == ControlState::Paused {
            *g = ControlState::Running;
            self.inner.cv.notify_all();
        }
    }

    /// 取消不可撤销；暂停中也会立刻醒来返回 Cancelled。
    pub fn cancel(&self) {
        let mut g = self.inner.state.lock().unwrap();
        *g = ControlState::Cancelled;
        self.inner.cv.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        self.state() == ControlState::Cancelled
    }

    pub fn is_paused(&self) -> bool {
        self.state() == ControlState::Paused
    }

    /// 帧边界检查点：Running 直接过；Paused 阻塞直到继续或取消；Cancelled 返回错误。
    pub fn checkpoint(&self) -> EngineResult<()> {
        let mut g = self.inner.state.lock().unwrap();
        loop {
            match *g {
                ControlState::Running => return Ok(()),
                ControlState::Cancelled => return Err(EngineError::Cancelled),
                ControlState::Paused => {
                    g = self.inner.cv.wait(g).unwrap();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn pause_blocks_then_resume_releases() {
        let c = Control::new();
        c.pause();
        let c2 = c.clone();
        let h = thread::spawn(move || c2.checkpoint().is_ok());
        thread::sleep(Duration::from_millis(60));
        assert_eq!(c.state(), ControlState::Paused);
        c.resume();
        assert!(h.join().unwrap());
    }

    #[test]
    fn cancel_wakes_paused_checkpoint_with_error() {
        let c = Control::new();
        c.pause();
        let c2 = c.clone();
        let h = thread::spawn(move || matches!(c2.checkpoint(), Err(EngineError::Cancelled)));
        thread::sleep(Duration::from_millis(60));
        c.cancel();
        assert!(h.join().unwrap());
        assert_eq!(c.state(), ControlState::Cancelled);
        // 取消后 resume 不会把它变回 Running
        c.resume();
        assert!(c.is_cancelled());
        assert!(matches!(c.checkpoint(), Err(EngineError::Cancelled)));
    }
}
