use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{write_json_atomic, Result};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Queued,
    Running,
    Paused,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Task {
    pub id: String,
    pub input_path: String,
    pub output_path: String,
    pub preset_id: String,
    pub status: TaskStatus,
    /// Unix 秒。
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default)]
    pub error: Option<String>,
    /// 失败后是否可重试（用户取消不算失败）。
    #[serde(default)]
    pub retryable: bool,
}

impl Task {
    pub fn now_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    pub fn new(
        id: String,
        input_path: impl Into<String>,
        output_path: impl Into<String>,
        preset_id: impl Into<String>,
    ) -> Self {
        let now = Self::now_secs();
        Self {
            id,
            input_path: input_path.into(),
            output_path: output_path.into(),
            preset_id: preset_id.into(),
            status: TaskStatus::Queued,
            created_at: now,
            updated_at: now,
            error: None,
            retryable: false,
        }
    }

    pub fn touch(&mut self) {
        self.updated_at = Self::now_secs();
    }
}

/// 任务历史（`tasks.json`）：只保留最近 `limit` 条，供“最近处理”与崩溃恢复。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskStore {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub tasks: Vec<Task>,
}

fn default_schema() -> u32 {
    1
}
fn default_limit() -> usize {
    20
}

impl Default for TaskStore {
    fn default() -> Self {
        Self {
            schema: default_schema(),
            limit: default_limit(),
            tasks: Vec::new(),
        }
    }
}

impl TaskStore {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path)?;
        let mut s: TaskStore = serde_json::from_str(&raw)?;
        if s.limit == 0 {
            s.limit = default_limit();
        }
        // 上次进程退出时还在 Running/Paused 的任务不可能自动继续，标为 Failed 并允许重试
        for t in &mut s.tasks {
            if matches!(t.status, TaskStatus::Running | TaskStatus::Paused) {
                t.status = TaskStatus::Failed;
                t.error = Some("上次处理意外中断".into());
                t.retryable = true;
                t.touch();
            }
        }
        Ok(s)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_json_atomic(path, self)
    }

    pub fn upsert(&mut self, task: Task) {
        match self.tasks.iter_mut().find(|t| t.id == task.id) {
            Some(slot) => *slot = task,
            None => self.tasks.insert(0, task),
        }
        self.tasks.truncate(self.limit);
    }

    /// 最近处理：按更新时间倒序，最多 `n` 条。
    pub fn recent(&self, n: usize) -> Vec<&Task> {
        let mut v: Vec<&Task> = self.tasks.iter().collect();
        v.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
        v.truncate(n);
        v
    }

    /// 清空已结束的历史记录（完成 / 失败 / 取消），保留仍在进行中的任务。
    /// 只清记录，不删除磁盘上的输出文件。
    pub fn clear_finished(&mut self) {
        self.tasks.retain(|t| {
            matches!(
                t.status,
                TaskStatus::Queued | TaskStatus::Running | TaskStatus::Paused
            )
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_tasks_become_retryable_failures() {
        let dir = std::env::temp_dir().join(format!("dxvideo-tasks-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("tasks.json");
        let mut store = TaskStore::default();
        let mut t = Task::new("t1".into(), "in.mp4", "out.mp4", "clarity");
        t.status = TaskStatus::Running;
        store.upsert(t);
        store.save(&path).unwrap();

        let loaded = TaskStore::load(&path).unwrap();
        assert_eq!(loaded.tasks[0].status, TaskStatus::Failed);
        assert!(loaded.tasks[0].retryable);
        assert_eq!(loaded.tasks[0].error.as_deref(), Some("上次处理意外中断"));
    }

    #[test]
    fn clear_finished_keeps_only_active_tasks() {
        let mut store = TaskStore::default();
        let mut done = Task::new("done".into(), "a.mp4", "ao.mp4", "clarity");
        done.status = TaskStatus::Done;
        store.upsert(done);
        let mut failed = Task::new("failed".into(), "b.mp4", "bo.mp4", "clarity");
        failed.status = TaskStatus::Failed;
        store.upsert(failed);
        let mut running = Task::new("running".into(), "c.mp4", "co.mp4", "clarity");
        running.status = TaskStatus::Running;
        store.upsert(running);

        store.clear_finished();
        assert_eq!(store.tasks.len(), 1);
        assert_eq!(store.tasks[0].id, "running");
    }

    #[test]
    fn upsert_updates_in_place_and_recent_orders_by_update_time() {
        let mut store = TaskStore::default();
        let mut a = Task::new("a".into(), "a.mp4", "ao.mp4", "clarity");
        a.updated_at = 10;
        let mut b = Task::new("b".into(), "b.mp4", "bo.mp4", "clarity");
        b.updated_at = 20;
        store.upsert(a);
        store.upsert(b);
        assert_eq!(store.tasks.len(), 2);
        assert_eq!(store.recent(1)[0].id, "b");

        let mut a2 = store.tasks.iter().find(|t| t.id == "a").unwrap().clone();
        a2.status = TaskStatus::Done;
        a2.updated_at = 30;
        store.upsert(a2);
        assert_eq!(store.tasks.len(), 2);
        assert_eq!(store.recent(1)[0].id, "a");
        assert_eq!(store.recent(1)[0].status, TaskStatus::Done);
    }
}
