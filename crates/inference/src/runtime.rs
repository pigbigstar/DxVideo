use std::path::Path;

use ort::environment::Environment;

use crate::error::{InferenceError, InferenceResult};

/// 进程内唯一的 ORT 环境；`device_id` 决定 DirectML 用哪块 GPU（0 通常是独显）。
#[derive(Clone)]
pub struct Runtime {
    env: Environment,
    device_id: i32,
    dll_path: String,
}

impl Runtime {
    pub fn init(dll_path: &Path, device_id: i32) -> InferenceResult<Self> {
        if !dll_path.is_file() {
            return Err(InferenceError::Runtime(format!(
                "找不到运行库 {}",
                dll_path.display()
            )));
        }
        let dll = dll_path.to_string_lossy().to_string();
        let env = ort::init_from(dll.as_str())
            .map_err(|e| InferenceError::Runtime(e.to_string()))?
            .with_name("dxvideo")
            .build()
            .map_err(|e| InferenceError::Runtime(e.to_string()))?;
        Ok(Self {
            env,
            device_id,
            dll_path: dll,
        })
    }

    pub fn env(&self) -> &Environment {
        &self.env
    }

    pub fn device_id(&self) -> i32 {
        self.device_id
    }

    pub fn dll_path(&self) -> &str {
        &self.dll_path
    }
}
