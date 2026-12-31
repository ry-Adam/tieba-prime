//! 单实例系统锁：常驻服务与定时唤醒共用同一把锁，避免同一份数据被两个进程同时处理。
//!
//! 只依赖操作系统的咨询锁：进程无论如何退出都会自动释放，
//! 不读写进程编号、不判断文件是否存在，也从不删除锁文件。

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{Context, Result, anyhow};
use sqlx::{Connection, PgConnection, sqlite::SqliteConnectOptions};

pub const LOCK_FILE_NAME: &str = "due-runner.lock";
/// PostgreSQL 咨询锁编号（作用范围为当前数据库）
const PG_LOCK_KEY: i64 = 0x5450_5249_4D45_0001;

/// 持有期间其他进程无法取得同一把锁；释放（或进程退出）即解锁
pub struct InstanceLock {
    _files: Vec<File>,
    _pg: Option<PgConnection>,
}

pub enum LockOutcome {
    Acquired(InstanceLock),
    /// 已有另一个实例在运行
    Busy,
    /// 内存数据库，没有可共享的数据，无需加锁
    NotNeeded,
}

pub fn is_postgres_url(url: &str) -> bool {
    let url = url.trim();
    url.starts_with("postgres://") || url.starts_with("postgresql://")
}

/// 取得 SQLite 数据库文件路径；内存数据库与 PostgreSQL 返回 `None`
pub fn sqlite_file_path(url: &str) -> Option<PathBuf> {
    let url = url.trim();
    if is_postgres_url(url) || url.contains(":memory:") || url.contains("mode=memory") {
        return None;
    }
    if !url.starts_with("sqlite:") {
        return Some(PathBuf::from(url));
    }
    let file = SqliteConnectOptions::from_str(url)
        .ok()?
        .get_filename()
        .to_path_buf();
    // Windows 地址形如 sqlite:///C:/dir/x.db，去掉盘符前多余的斜杠
    let text = file.to_string_lossy();
    let bytes = text.as_bytes();
    if bytes.len() > 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
        return Some(PathBuf::from(&text[1..]));
    }
    Some(file)
}

fn dir_of(file: &Path) -> Option<PathBuf> {
    let resolved = if file.is_relative() {
        std::env::current_dir().ok()?.join(file)
    } else {
        file.to_path_buf()
    };
    match resolved.parent() {
        Some(p) if !p.as_os_str().is_empty() && p != Path::new(".") => Some(p.to_path_buf()),
        _ => None,
    }
}

/// 数据库所在目录：锁文件与密钥文件的默认位置；仅内存库返回 `None`
pub fn database_dir(url: &str) -> Option<PathBuf> {
    sqlite_file_path(url).and_then(|f| dir_of(&f))
}

fn fallback_lock_dir() -> PathBuf {
    std::env::temp_dir().join("tieba-prime-locks")
}

fn lock_file_name_for_db(database_url: &str) -> String {
    use sha2::{Digest, Sha256};
    let Some(db_path) = sqlite_file_path(database_url) else {
        return LOCK_FILE_NAME.to_string();
    };
    let key = db_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| db_path.to_string_lossy().into_owned());
    let digest = Sha256::digest(key.as_bytes());
    format!("due-runner-{}.lock", hex::encode(&digest[..6]))
}

fn open_lock_file(dir: &Path, lock_file_name: &str) -> Result<File> {
    let path = dir.join(lock_file_name);
    if let Ok(meta) = std::fs::symlink_metadata(&path)
        && !meta.file_type().is_file()
    {
        return Err(anyhow!("运行锁不是普通文件，已停止"));
    }
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(&path).context("无法打开运行锁")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // 打开后再核对一次，防止检查与打开之间被换成符号链接
        let opened = file.metadata()?;
        let on_disk = std::fs::symlink_metadata(&path)?;
        if !on_disk.file_type().is_file()
            || on_disk.ino() != opened.ino()
            || on_disk.dev() != opened.dev()
        {
            return Err(anyhow!("运行锁文件被替换，已停止"));
        }
        if opened.permissions().mode() & 0o077 != 0 {
            file.set_permissions(std::fs::Permissions::from_mode(0o600))
                .context("无法收紧运行锁权限")?;
        }
    }
    Ok(file)
}

/// 非阻塞地尝试取得数据目录（及数据库所在目录）的运行锁
pub async fn try_acquire(database_url: &str, data_dir: Option<&Path>) -> Result<LockOutcome> {
    if is_postgres_url(database_url) {
        let mut conn = PgConnection::connect(database_url.trim())
            .await
            .context("连接 PostgreSQL 数据库失败")?;
        let got: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
            .bind(PG_LOCK_KEY)
            .fetch_one(&mut conn)
            .await
            .context("申请数据库运行锁失败")?;
        return Ok(if got {
            LockOutcome::Acquired(InstanceLock {
                _files: Vec::new(),
                _pg: Some(conn),
            })
        } else {
            LockOutcome::Busy
        });
    }

    // 数据目录与数据库所在目录通常相同；不同时两处都要锁住，
    // 这样只知道数据库地址的常驻服务也能与定时唤醒互斥。
    // 若数据库为无目录前缀的相对路径（如 sqlite://tieba_prime.db）且未传 data_dir，
    // 则落到系统临时目录，绝不在当前工作目录/仓库根目录创建 due-runner.lock。
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut candidates: Vec<PathBuf> = [data_dir.map(Path::to_path_buf), database_dir(database_url)]
        .into_iter()
        .flatten()
        .collect();
    if candidates.is_empty() && sqlite_file_path(database_url).is_some() {
        let tmp = fallback_lock_dir();
        std::fs::create_dir_all(&tmp).context("无法创建运行锁临时目录")?;
        candidates.push(tmp);
    }
    for dir in candidates {
        let dir = dir.canonicalize().context("数据目录不可用")?;
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    if dirs.is_empty() {
        return Ok(LockOutcome::NotNeeded);
    }
    let lock_file_name = lock_file_name_for_db(database_url);
    let mut files = Vec::with_capacity(dirs.len());
    for dir in &dirs {
        let file = open_lock_file(dir, &lock_file_name)?;
        match file.try_lock() {
            Ok(()) => files.push(file),
            Err(TryLockError::WouldBlock) => return Ok(LockOutcome::Busy),
            Err(TryLockError::Error(err)) => {
                return Err(anyhow!("当前文件系统不支持运行锁：{err}"));
            }
        }
    }
    Ok(LockOutcome::Acquired(InstanceLock {
        _files: files,
        _pg: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tp-lock-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn derives_paths_from_database_urls() {
        let f = |u: &str| sqlite_file_path(u).map(|p| p.to_string_lossy().into_owned());
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(f("sqlite:///data/a.db?mode=rwc").as_deref(), Some("/data/a.db"));
        assert_eq!(f("sqlite:///C:/x/a.db?mode=rwc").as_deref(), Some("C:/x/a.db"));
        assert_eq!(f("sqlite://tieba_prime.db").as_deref(), Some("tieba_prime.db"));
        assert_eq!(f("/plain/a.db").as_deref(), Some("/plain/a.db"));
        assert_eq!(f("sqlite::memory:"), None);
        assert_eq!(f("postgres://h/db"), None);
        // Wave 3C (R5-P2-2): 相对 SQLite 路径按 cwd 解析，不再回退到共享 /tmp/tieba-prime-locks
        assert_eq!(database_dir("sqlite://a.db"), Some(cwd.clone()));
        assert_eq!(database_dir("sqlite://nested/a.db"), Some(cwd.join("nested")));
        assert_eq!(
            database_dir("sqlite:///var/lib/tieba/a.db"),
            Some(PathBuf::from("/var/lib/tieba"))
        );
    }

    #[tokio::test]
    async fn bare_relative_db_url_resolves_against_cwd_not_shared_tmp() {
        let cwd = std::env::current_dir().unwrap();
        let lock_name = lock_file_name_for_db("sqlite://tieba_prime_unit_test_bare.db");
        let cwd_lock = cwd.join(&lock_name);
        let shared_tmp_lock = std::env::temp_dir()
            .join("tieba-prime-locks")
            .join(&lock_name);
        let existed_in_cwd = cwd_lock.exists();
        let existed_in_tmp = shared_tmp_lock.exists();
        let outcome = try_acquire("sqlite://tieba_prime_unit_test_bare.db", None)
            .await
            .unwrap();
        assert!(matches!(outcome, LockOutcome::Acquired(_)));
        assert!(cwd_lock.exists(), "相对路径应锁定 cwd 下按数据库文件名哈希生成的锁文件");
        assert_eq!(
            shared_tmp_lock.exists(),
            existed_in_tmp,
            "不应再回退到共享 /tmp/tieba-prime-locks/due-runner.lock"
        );
        drop(outcome);
        if !existed_in_cwd {
            let _ = std::fs::remove_file(&cwd_lock);
        }
    }

    #[tokio::test]
    async fn second_holder_is_busy_until_release() {
        let dir = temp_dir();
        let url = format!("sqlite://{}?mode=rwc", dir.join("tieba-prime.db").display());
        let LockOutcome::Acquired(first) = try_acquire(&url, Some(&dir)).await.unwrap() else {
            panic!("首次应取得锁");
        };
        // 只知道数据库地址的一方也必须看到同一把锁
        assert!(matches!(
            try_acquire(&url, None).await.unwrap(),
            LockOutcome::Busy
        ));
        drop(first);
        assert!(matches!(
            try_acquire(&url, Some(&dir)).await.unwrap(),
            LockOutcome::Acquired(_)
        ));
        let lock_path = dir.join(lock_file_name_for_db(&url));
        assert!(lock_path.exists(), "锁文件不应被删除");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&lock_path)
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn distinct_sqlite_files_in_same_dir_do_not_collide() {
        let dir = temp_dir();
        let url_a = format!("sqlite://{}", dir.join("a.db").display());
        let url_b = format!("sqlite://{}", dir.join("b.db").display());
        let LockOutcome::Acquired(_a) = try_acquire(&url_a, Some(&dir)).await.unwrap() else {
            panic!("first lock should succeed");
        };
        assert!(matches!(
            try_acquire(&url_b, Some(&dir)).await.unwrap(),
            LockOutcome::Acquired(_)
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn symlinked_lock_is_refused() {
        let dir = temp_dir();
        std::fs::write(dir.join("other"), "keep").unwrap();
        std::os::unix::fs::symlink(dir.join("other"), dir.join(LOCK_FILE_NAME)).unwrap();
        assert!(try_acquire("sqlite::memory:", Some(&dir)).await.is_err());
        assert_eq!(std::fs::read_to_string(dir.join("other")).unwrap(), "keep");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
