//! 配置落盘：先校验、再备份、再原子写。
//!
//! 不变量：
//! - 校验不过不落盘，原文件一个字节都不动。
//! - 每次覆盖前先备份，最多保留最近 10 份。
//! - 写入走「临时文件 + rename」，并把权限收到 0600。
//! - 读不到或解析失败时回落到默认配置，并把原因报出来，不静默吞掉。
//! - v1（悬浮球时代）的配置读入时迁移成 v2：只保留仍合法的按钮，source 记为 migrated。

use crate::core::{migrate_v1, upgrade_legacy_defaults, validate, Button, Config};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// 最多保留的备份份数。
pub const BACKUP_MAX: usize = 10;

pub fn config_dir() -> PathBuf {
    if let Ok(p) = std::env::var("SOULFLOAT_CONFIG_DIR") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join("Library/Application Support/soul-float")
    }
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(base).join("soul-float")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        PathBuf::from(".").join("soul-float")
    }
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

/// 配置文件的指纹：mtime（纳秒）+ 长度。用来发现「磁盘上的配置被外部改过」。
/// 文件不存在时返回 None，和「刚被删掉」一样会触发一次重读。
pub fn fingerprint(dir: &Path) -> Option<(u128, u64)> {
    fp_of(&dir.join("config.json"))
}

fn fp_of(path: &Path) -> Option<(u128, u64)> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((mtime, meta.len()))
}

#[derive(Debug, Clone)]
pub struct Load {
    pub config: Config,
    /// file / default / parse-error
    pub source: String,
    /// 读到的配置本身的问题，或解析失败的原因。
    pub issues: Vec<String>,
}

pub fn load() -> Load {
    load_from(&config_dir())
}

pub fn load_from(dir: &Path) -> Load {
    let path = dir.join("config.json");
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => {
            return Load {
                config: Config::default(),
                source: "default".to_string(),
                issues: Vec::new(),
            }
        }
    };
    let value: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            return Load {
                config: Config::default(),
                source: "parse-error".to_string(),
                issues: vec![format!("配置解析失败，已回落到默认配置：{e}")],
            }
        }
    };
    if value.get("version").and_then(|v| v.as_u64()) == Some(1) {
        let buttons: Vec<Button> = value
            .get("buttons")
            .cloned()
            .and_then(|b| serde_json::from_value(b).ok())
            .unwrap_or_default();
        return Load {
            config: migrate_v1(buttons),
            source: "migrated".to_string(),
            issues: vec!["配置来自 v1（悬浮球版本），已迁移：保留仍合法的按钮，其余取默认值；下次保存时写成 v2".to_string()],
        };
    }
    match serde_json::from_value::<Config>(value) {
        Ok(mut cfg) => {
            // 老默认条按新默认整理一次（只认「前 19 个还是旧顺序且没改过」的配置，
            // 改过顺序 / 名字的保持原样）。读入不改磁盘，下次保存才写回 defaults_rev。
            upgrade_legacy_defaults(&mut cfg);
            let issues = validate(&cfg);
            Load {
                config: cfg,
                source: "file".to_string(),
                issues,
            }
        }
        Err(e) => Load {
            config: Config::default(),
            source: "parse-error".to_string(),
            issues: vec![format!("配置解析失败，已回落到默认配置：{e}")],
        },
    }
}

pub fn save(cfg: &Config) -> Result<(), String> {
    save_with_fingerprint(&config_dir(), cfg).map(|_| ())
}

pub fn save_to(dir: &Path, cfg: &Config) -> Result<(), String> {
    save_with_fingerprint(dir, cfg).map(|_| ())
}

/// 保存并返回 `(指纹, 内容是否真的变了)`。
/// 指纹取自临时文件（rename 保留 inode 与 mtime），这样「保存之后、stat 之前」被外部写入的
/// 文件不会被误记成我们自己的指纹。内容与磁盘上一模一样时直接返回，不写盘、不产生备份、
/// 也不推进调用方的配置版本号——否则「点一下拖宽条没拖动」都会被当成一次配置改动。
pub fn save_with_fingerprint(dir: &Path, cfg: &Config) -> Result<((u128, u64), bool), String> {
    let _lock = lock_writer(dir)?;
    save_locked(dir, cfg)
}

// App 和 CLI 共用短期写锁。读盘检查与替换必须在同一把锁内完成。
pub(crate) fn lock_writer(dir: &Path) -> Result<fs::File, String> {
    fs::create_dir_all(dir).map_err(|e| format!("创建配置目录失败：{e}"))?;
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("config.lock"))
        .map_err(|e| format!("打开配置锁失败：{e}"))?;
    for _ in 0..100 {
        if crate::single::lock_exclusive(&file) {
            return Ok(file);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    Err("配置写锁不可用，请稍后重试".into())
}

pub(crate) fn save_locked(dir: &Path, cfg: &Config) -> Result<((u128, u64), bool), String> {
    let issues = validate(cfg);
    if !issues.is_empty() {
        return Err(issues.join("；"));
    }
    fs::create_dir_all(dir).map_err(|e| format!("创建配置目录失败：{e}"))?;
    let path = dir.join("config.json");
    let text = serde_json::to_string_pretty(cfg).map_err(|e| format!("序列化失败：{e}"))?;
    if let Ok(old) = fs::read_to_string(&path) {
        if old == text {
            let fp = fp_of(&path).ok_or_else(|| "读取配置指纹失败".to_string())?;
            return Ok((fp, false));
        }
    }
    if path.exists() {
        backup(dir, &path)?;
    }

    let tmp = dir.join("config.json.tmp");
    // 上一次保存崩溃留下的临时文件可能带着旧权限：先删掉，保证下面一定是新建的 0600
    let _ = fs::remove_file(&tmp);
    {
        // 临时文件从创建那一刻就是 0600：先建后 chmod 会留一个同机其他用户能读到的窗口
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts
            .open(&tmp)
            .map_err(|e| format!("写临时文件失败：{e}"))?;
        f.write_all(text.as_bytes())
            .map_err(|e| format!("写入失败：{e}"))?;
        f.sync_all().map_err(|e| format!("落盘失败：{e}"))?;
    }
    restrict(&tmp)?;
    let fp = fp_of(&tmp).ok_or_else(|| "读取临时文件指纹失败".to_string())?;
    fs::rename(&tmp, &path).map_err(|e| format!("替换配置失败：{e}"))?;
    Ok((fp, true))
}

/// 恢复默认配置（同样走校验、备份、原子写）。
pub fn reset() -> Result<Config, String> {
    reset_in(&config_dir())
}

pub fn reset_in(dir: &Path) -> Result<Config, String> {
    let cfg = Config::default();
    save_to(dir, &cfg)?;
    Ok(cfg)
}

fn backup(dir: &Path, path: &Path) -> Result<(), String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mut stamp = stamp;
    while dir.join(format!("config.{stamp}.json.bak")).exists() {
        stamp += 1;
    }
    let name = format!("config.{stamp}.json.bak");
    fs::copy(path, dir.join(name)).map_err(|e| format!("备份失败：{e}"))?;
    prune(dir);
    Ok(())
}

fn backups(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = match fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("config.") && n.ends_with(".json.bak"))
                    .unwrap_or(false)
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    out.sort();
    out
}

fn prune(dir: &Path) {
    let list = backups(dir);
    if list.len() <= BACKUP_MAX {
        return;
    }
    for p in &list[..list.len() - BACKUP_MAX] {
        let _ = fs::remove_file(p);
    }
}

#[cfg(unix)]
fn restrict(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("设置权限失败：{e}"))
}

#[cfg(not(unix))]
fn restrict(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    // 测试先取默认值再按用例改字段，比写一长串结构体字面量更直观。
    #![allow(clippy::field_reassign_with_default)]

    use super::*;
    use crate::core::Button;

    #[test]
    fn concurrent_writers_keep_each_version() {
        let dir = tmp("concurrent");
        let barrier = std::sync::Barrier::new(5);
        std::thread::scope(|scope| {
            for cols in 1..=5 {
                let (dir, gate) = (&dir, &barrier);
                scope.spawn(move || {
                    gate.wait();
                    save_to(
                        dir,
                        &Config {
                            cols,
                            ..Default::default()
                        },
                    )
                    .unwrap();
                });
            }
        });
        let mut versions = backups(&dir);
        versions.push(dir.join("config.json"));
        let mut cols: Vec<_> = versions
            .iter()
            .map(|p| {
                serde_json::from_slice::<Config>(&fs::read(p).unwrap())
                    .unwrap()
                    .cols
            })
            .collect();
        cols.sort();
        assert_eq!(cols, [1, 2, 3, 4, 5]);
    }

    fn tmp(tag: &str) -> PathBuf {
        let base =
            std::env::temp_dir().join(format!("soul-float-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn 缺文件时回落到默认配置() {
        let dir = tmp("missing");
        let l = load_from(&dir);
        assert_eq!(l.source, "default");
        assert!(l.issues.is_empty());
        assert_eq!(l.config, Config::default());
    }

    #[test]
    fn 保存后能原样读回() {
        let dir = tmp("roundtrip");
        let mut cfg = Config::default();
        cfg.theme = crate::core::Theme::Dark;
        cfg.mode = crate::core::Mode::Touch;
        cfg.cols = 3;
        cfg.buttons
            .push(Button::with_arg("openUrl", "https://example.com"));
        save_to(&dir, &cfg).unwrap();
        let l = load_from(&dir);
        assert_eq!(l.source, "file");
        assert!(l.issues.is_empty());
        assert_eq!(l.config, cfg);
    }

    #[test]
    fn 校验不过不落盘且原文件不动() {
        let dir = tmp("reject");
        let good = Config::default();
        save_to(&dir, &good).unwrap();
        let before = fs::read_to_string(dir.join("config.json")).unwrap();

        let mut bad = Config::default();
        bad.buttons[0] = Button::new("不存在");
        assert!(save_to(&dir, &bad).is_err());

        let after = fs::read_to_string(dir.join("config.json")).unwrap();
        assert_eq!(before, after, "校验失败不得改动原文件");
        assert_eq!(backups(&dir).len(), 0, "校验失败不得产生备份");
    }

    #[test]
    fn 每次覆盖前备份且最多保留十份() {
        let dir = tmp("backup");
        let mut cfg = Config::default();
        for i in 0..15 {
            cfg.cols = 1 + (i % 5) as u32;
            save_to(&dir, &cfg).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let list = backups(&dir);
        assert_eq!(list.len(), BACKUP_MAX, "备份必须裁到 {BACKUP_MAX} 份");
    }

    #[test]
    fn 坏文件回落到默认并报出原因() {
        let dir = tmp("corrupt");
        fs::write(dir.join("config.json"), "{ 这不是 json").unwrap();
        let l = load_from(&dir);
        assert_eq!(l.source, "parse-error");
        assert!(!l.issues.is_empty());
        assert_eq!(l.config, Config::default());
    }

    #[test]
    fn 恢复默认会备份旧配置() {
        let dir = tmp("reset");
        let mut cfg = Config::default();
        cfg.cols = 5;
        save_to(&dir, &cfg).unwrap();
        let fresh = reset_in(&dir).unwrap();
        assert_eq!(fresh, Config::default());
        assert_eq!(load_from(&dir).config, Config::default());
        assert_eq!(backups(&dir).len(), 1);
    }

    #[test]
    fn v1_配置读入时迁移且不改原文件() {
        let dir = tmp("migrate");
        let old = r#"{"version":1,"layout":"row","gridCols":3,"direction":"auto","defaultExpanded":false,
            "buttons":[{"id":"maximize"},{"id":"ghost"},{"id":"openUrl","arg":"https://example.com"}],
            "ball":{"x":0,"y":0}}"#;
        fs::write(dir.join("config.json"), old).unwrap();
        let l = load_from(&dir);
        assert_eq!(l.source, "migrated");
        assert_eq!(l.config.version, crate::core::CONFIG_VERSION);
        assert_eq!(l.config.buttons.len(), 2);
        assert!(validate(&l.config).is_empty());
        assert!(!l.issues.is_empty(), "迁移必须告诉用户");
        assert_eq!(
            fs::read_to_string(dir.join("config.json")).unwrap(),
            old,
            "读入不得改动原文件"
        );
    }

    #[cfg(unix)]
    #[test]
    fn 配置文件权限是_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp("perm");
        save_to(&dir, &Config::default()).unwrap();
        let mode = fs::metadata(dir.join("config.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn 指纹随写入变化_外部改动能被发现() {
        let dir = tmp("fingerprint");
        assert!(fingerprint(&dir).is_none(), "没有文件时没有指纹");
        save_to(&dir, &Config::default()).unwrap();
        let a = fingerprint(&dir);
        assert!(a.is_some());
        assert_eq!(fingerprint(&dir), a, "没动过就不该变");
        let mut cfg = Config::default();
        cfg.buttons.push(Button::new("tab"));
        save_to(&dir, &cfg).unwrap();
        assert_ne!(
            fingerprint(&dir),
            a,
            "写一次指纹就得变，否则外部改动检测不到"
        );
    }

    #[test]
    fn 保存返回的指纹就是落盘后的指纹_内容没变不重写() {
        let dir = tmp("save-fp");
        let cfg = Config::default();
        let (fp, changed) = save_with_fingerprint(&dir, &cfg).unwrap();
        assert!(changed);
        assert_eq!(Some(fp), fingerprint(&dir), "rename 后指纹必须与返回值一致");
        let (fp2, changed2) = save_with_fingerprint(&dir, &cfg).unwrap();
        assert!(
            !changed2,
            "内容一样就不该重写，否则一次没拖动的点击也会推进版本号"
        );
        assert_eq!(Some(fp2), fingerprint(&dir));
        assert_eq!(backups(&dir).len(), 0, "内容没变不产生备份");
    }
}
