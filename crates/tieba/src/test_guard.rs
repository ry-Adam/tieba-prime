//! 真号测试双白名单硬围栏（L2 安全锁）
//!
//! 当环境变量 `TIEBA_PRIME_TEST_GUARD=1` 或 `TIEBA_PRIME_TEST_MODE=1` 启用时，所有写操作必须同时命中：
//! 1. `TIEBA_PRIME_TEST_ALLOWED_FIDS`（逗号分隔贴吧 fid）
//! 2. `TIEBA_PRIME_TEST_ALLOWED_TARGETS`（逗号分隔测试小号 portrait 或 user_id，同时校验帖子作者及申诉人）

use std::collections::HashSet;
use thiserror::Error;

#[derive(Debug, Clone, Error)]
pub enum TestGuardError {
    #[error("真号测试安全围栏拒绝写入：贴吧 fid={0} 不在允许白名单内")]
    ForumNotAllowed(i64),
    #[error("真号测试安全围栏拒绝写入：目标用户不在允许测试小号白名单内")]
    TargetNotAllowed(String),
    #[error("真号测试安全围栏已开启，但未配置允许白名单（请设置 TIEBA_PRIME_TEST_ALLOWED_FIDS）")]
    EmptyForumWhitelist,
    #[error(
        "真号测试安全围栏已开启，但未配置目标小号白名单（请设置 TIEBA_PRIME_TEST_ALLOWED_TARGETS）"
    )]
    EmptyTargetWhitelist,
}

#[derive(Debug, Clone, Default)]
pub struct TestWriteGuard {
    pub enabled: bool,
    pub allowed_fids: HashSet<i64>,
    pub allowed_targets: HashSet<String>,
}

impl TestWriteGuard {
    /// 是否处于测试模式（任一开关启用即生效）
    pub fn test_mode_requested() -> bool {
        ["TIEBA_PRIME_TEST_GUARD", "TIEBA_PRIME_TEST_MODE"]
            .iter()
            .any(|key| {
                std::env::var(key).is_ok_and(|v| {
                    matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
                })
            })
    }

    /// 启动无人值守写操作前的检查：测试模式下两份白名单都必须存在、非空且不含非法项。
    pub fn preflight_from_env() -> Result<(), TestGuardError> {
        if !Self::test_mode_requested() {
            return Ok(());
        }
        let read = |key: &str| std::env::var(key).unwrap_or_default();
        Self::preflight_lists(
            &read("TIEBA_PRIME_TEST_ALLOWED_FIDS"),
            &read("TIEBA_PRIME_TEST_ALLOWED_TARGETS"),
        )
    }

    fn preflight_lists(fids: &str, targets: &str) -> Result<(), TestGuardError> {
        let items = |raw: &str| -> Vec<String> {
            raw.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        };
        let fids = items(fids);
        if fids.is_empty() || fids.iter().any(|s| !s.parse::<i64>().is_ok_and(|n| n > 0)) {
            return Err(TestGuardError::EmptyForumWhitelist);
        }
        let targets = items(targets);
        if targets.is_empty() || targets.iter().any(|t| t.chars().any(char::is_whitespace)) {
            return Err(TestGuardError::EmptyTargetWhitelist);
        }
        Ok(())
    }

    pub fn from_env() -> Self {
        let enabled = Self::test_mode_requested();
        let allowed_fids = std::env::var("TIEBA_PRIME_TEST_ALLOWED_FIDS")
            .unwrap_or_default()
            .split(',')
            .filter_map(|s| s.trim().parse::<i64>().ok())
            .collect();
        let allowed_targets = std::env::var("TIEBA_PRIME_TEST_ALLOWED_TARGETS")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        Self {
            enabled,
            allowed_fids,
            allowed_targets,
        }
    }

    pub fn check_forum_write(&self, fid: i64) -> Result<(), TestGuardError> {
        if !self.enabled {
            return Ok(());
        }
        if self.allowed_fids.is_empty() {
            return Err(TestGuardError::EmptyForumWhitelist);
        }
        if !self.allowed_fids.contains(&fid) {
            return Err(TestGuardError::ForumNotAllowed(fid));
        }
        Ok(())
    }

    pub fn check_target_write(&self, fid: i64, target_id: &str) -> Result<(), TestGuardError> {
        self.check_forum_write(fid)?;
        if !self.enabled {
            return Ok(());
        }
        if self.allowed_targets.is_empty() {
            return Err(TestGuardError::EmptyTargetWhitelist);
        }
        if target_id.is_empty() || !self.allowed_targets.contains(target_id) {
            return Err(TestGuardError::TargetNotAllowed(target_id.to_string()));
        }
        Ok(())
    }

    /// 仅校验目标用户/会话（适用于私信等无贴吧 `fid` 归属的写操作）。
    pub fn check_target_only(&self, target: &str) -> Result<(), TestGuardError> {
        if !self.enabled {
            return Ok(());
        }
        if self.allowed_targets.is_empty() {
            return Err(TestGuardError::EmptyTargetWhitelist);
        }
        let trimmed = target.trim();
        if trimmed.is_empty() || !self.allowed_targets.contains(trimmed) {
            return Err(TestGuardError::TargetNotAllowed(trimmed.to_string()));
        }
        Ok(())
    }
}

impl TestWriteGuard {
    /// 校验目标用户（同时兼容 user_id 与 portrait 两种白名单标识）。
    /// 仅在调用方已经从同一条服务端记录取得编号与头像时使用。
    pub fn check_user_write(
        &self,
        fid: i64,
        uid: i64,
        portrait: &str,
    ) -> Result<(), TestGuardError> {
        self.check_identity(fid, uid, portrait)
    }

    /// 仅在调用方已经从同一条服务端记录取得编号与头像时使用。
    pub(crate) fn check_identity(
        &self,
        fid: i64,
        uid: i64,
        portrait: &str,
    ) -> Result<(), TestGuardError> {
        if uid > 0 && self.allowed_targets.contains(&uid.to_string()) {
            self.check_target_write(fid, &uid.to_string())
        } else {
            self.check_target_write(fid, portrait)
        }
    }

    pub(crate) fn check_scope(&self, fid: i64) -> Result<(), TestGuardError> {
        self.check_forum_write(fid)?;
        if self.enabled && self.allowed_targets.is_empty() {
            return Err(TestGuardError::EmptyTargetWhitelist);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_blocks_non_whitelisted_forum_and_target() {
        let guard = TestWriteGuard {
            enabled: true,
            allowed_fids: [1001].into_iter().collect(),
            allowed_targets: ["tb.1.test_alt".to_string()].into_iter().collect(),
        };
        assert!(guard.check_target_write(1001, "tb.1.test_alt").is_ok());
        assert!(matches!(
            guard.check_target_write(9999, "tb.1.test_alt"),
            Err(TestGuardError::ForumNotAllowed(9999))
        ));
        assert!(matches!(
            guard.check_target_write(1001, "tb.1.innocent"),
            Err(TestGuardError::TargetNotAllowed(_))
        ));
    }

    #[test]
    fn check_user_write_accepts_numeric_uid_or_portrait() {
        let uid_guard = TestWriteGuard {
            enabled: true,
            allowed_fids: [1001].into_iter().collect(),
            allowed_targets: ["2002".to_string()].into_iter().collect(),
        };
        assert!(uid_guard.check_user_write(1001, 2002, "tb.1.test_alt").is_ok());
        assert!(matches!(
            uid_guard.check_user_write(1001, 2004, "tb.1.fisher"),
            Err(TestGuardError::TargetNotAllowed(_))
        ));
        assert!(uid_guard.check_scope(1001).is_ok());
    }

    #[test]
    fn preflight_requires_both_valid_whitelists() {
        assert!(TestWriteGuard::preflight_lists("1001", "tb.1.test_alt").is_ok());
        assert!(TestWriteGuard::preflight_lists("", "tb.1.test_alt").is_err());
        assert!(TestWriteGuard::preflight_lists("1001", " , ").is_err());
        assert!(TestWriteGuard::preflight_lists("1001,abc", "tb.1.test_alt").is_err());
        assert!(TestWriteGuard::preflight_lists("0", "tb.1.test_alt").is_err());
    }

    #[test]
    fn check_target_only_enforces_whitelist_when_enabled() {
        let guard = TestWriteGuard {
            enabled: true,
            allowed_fids: HashSet::new(),
            allowed_targets: ["4986117562".into(), "tb.1.test_alt".into()]
                .into_iter()
                .collect(),
        };
        assert!(guard.check_target_only("4986117562").is_ok());
        assert!(guard.check_target_only("tb.1.test_alt").is_ok());
        assert!(guard.check_target_only(" 4986117562 ").is_ok());
        assert!(matches!(
            guard.check_target_only("9999999"),
            Err(TestGuardError::TargetNotAllowed(_))
        ));
        assert!(matches!(
            guard.check_target_only(""),
            Err(TestGuardError::TargetNotAllowed(_))
        ));

        let empty_guard = TestWriteGuard {
            enabled: true,
            allowed_fids: [1001].into_iter().collect(),
            allowed_targets: HashSet::new(),
        };
        assert!(matches!(
            empty_guard.check_target_only("4986117562"),
            Err(TestGuardError::EmptyTargetWhitelist)
        ));

        let disabled = TestWriteGuard::default();
        assert!(disabled.check_target_only("anyone").is_ok());
    }
}
