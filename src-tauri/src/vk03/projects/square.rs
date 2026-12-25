//! Coordinate the two existing cold-plate files while keeping their formats intact.
use super::{atomic_write, err, read_optional, version, Result};
use std::fs;
use std::path::Path;

const LAYOUT: &str = "a005-studio.json";
const JOURNAL: &str = "square-transaction.json";

// config.json is the commit point. Never restore over a file edited independently
// between a crash and the next launch. Both paths are fixed by Lite.
#[derive(serde::Serialize, serde::Deserialize)]
struct Transaction {
    old_display: Option<String>,
    new_display: String,
    old_layout: Option<String>,
    new_layout: String,
}

fn revision(bytes: &Option<Vec<u8>>) -> Option<String> {
    bytes.as_deref().map(version)
}

pub(crate) fn recover_square(display: &Path) -> Result<()> {
    let journal = display.with_file_name(JOURNAL);
    let Some(payload) = read_optional(&journal)? else {
        return Ok(());
    };
    let record: Transaction = serde_json::from_slice(&payload)
        .map_err(|e| format!("方屏事务记录无法读取，请保留文件并检查：{e}"))?;
    let layout = display.with_file_name(LAYOUT);
    let current = read_optional(&layout)?;
    let actual = revision(&read_optional(display)?);
    let updated = revision(&current).as_ref() == Some(&record.new_layout);
    if actual == record.old_display && updated {
        if let Some(previous) = &record.old_layout {
            atomic_write(&layout, previous.as_bytes())?;
        } else {
            fs::remove_file(layout).map_err(err)?;
        }
    } else if !(actual.as_ref() == Some(&record.new_display) && updated
        || actual == record.old_display
            && current.as_deref() == record.old_layout.as_deref().map(str::as_bytes))
    {
        return Err("方屏配置已被外部修改，未自动覆盖，请检查 square-transaction.json".into());
    }
    fs::remove_file(journal).map_err(err)
}

pub(crate) fn commit_square(display: &Path, config: &[u8], scene: &[u8]) -> Result<()> {
    recover_square(display)?;
    let old_display = read_optional(display)?;
    let layout = display.with_file_name(LAYOUT);
    let old_layout = read_optional(&layout)?;
    // Most edits change a widget only. They still cost just one atomic write.
    if old_display.as_deref() == Some(config) {
        return atomic_write(&layout, scene);
    }
    if old_layout.as_deref() == Some(scene) {
        return atomic_write(display, config);
    }
    let record = Transaction {
        old_display: revision(&old_display),
        new_display: version(config),
        old_layout: old_layout.map(String::from_utf8).transpose().map_err(err)?,
        new_layout: version(scene),
    };
    let journal = display.with_file_name(JOURNAL);
    atomic_write(&journal, &serde_json::to_vec(&record).map_err(err)?)?;
    if let Err(reason) = atomic_write(&layout, scene).and_then(|_| atomic_write(display, config)) {
        recover_square(display).map_err(|e| format!("方屏保存失败：{reason}，恢复待处理：{e}"))?;
        return Err(format!("方屏保存失败，已保留原有设置：{reason}"));
    }
    // After the commit point a leftover journal is safe to clean up on next use.
    let _ = fs::remove_file(journal);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_commit_on_restart_keeps_the_last_complete_pair() {
        let dir = std::env::temp_dir().join(format!("vk-studio-resume-{}", std::process::id()));
        let display = dir.join("config.json");
        let scene = dir.join(LAYOUT);
        let journal = dir.join(JOURNAL);
        let mut record = Transaction {
            old_display: None,
            new_display: version(b"new"),
            old_layout: None,
            new_layout: version(b"after"),
        };
        atomic_write(&journal, &serde_json::to_vec(&record).unwrap()).unwrap();
        atomic_write(&scene, b"after").unwrap();
        recover_square(&display).unwrap();
        assert!(!scene.exists() && !journal.exists() && !display.exists());

        record.old_display = Some(version(b"old"));
        record.old_layout = Some("before".into());
        commit_square(&display, b"old", b"before").unwrap();
        for step in 0..=2 {
            atomic_write(&journal, &serde_json::to_vec(&record).unwrap()).unwrap();
            if step >= 1 {
                atomic_write(&scene, b"after").unwrap();
            }
            if step == 2 {
                atomic_write(&display, b"new").unwrap();
            }
            recover_square(&display).unwrap();
            assert!(!journal.exists());
            assert_eq!(
                fs::read(&display).unwrap(),
                if step == 2 { b"new" } else { b"old" }
            );
            assert_eq!(
                fs::read_to_string(&scene).unwrap(),
                if step == 2 { "after" } else { "before" }
            );
        }
        atomic_write(&journal, &serde_json::to_vec(&record).unwrap()).unwrap();
        atomic_write(&scene, b"edited externally").unwrap();
        assert!(recover_square(&display).is_err());
        assert_eq!(fs::read(&scene).unwrap(), b"edited externally");
        fs::remove_file(journal).unwrap();
        fs::remove_file(display).unwrap();
        fs::remove_file(scene).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn failed_second_write_restores_both_files() {
        let dir = std::env::temp_dir().join(format!("vk-studio-pair-{}", std::process::id()));
        let display = dir.join("config.json");
        let scene = dir.join("a005-studio.json");
        commit_square(&display, b"old", b"before").unwrap();
        fs::create_dir(display.with_extension("json.tmp")).unwrap();
        let result = commit_square(&display, b"new", b"after");
        fs::remove_dir(display.with_extension("json.tmp")).unwrap();
        let actual = (fs::read(&display).unwrap(), fs::read(&scene).unwrap());
        fs::remove_file(display).unwrap();
        fs::remove_file(scene).unwrap();
        fs::remove_dir(dir).unwrap();
        assert!(result.is_err());
        assert_eq!(actual, (b"old".to_vec(), b"before".to_vec()));
    }
}
