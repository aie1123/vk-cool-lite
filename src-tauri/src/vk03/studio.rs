//! Commit cold-plate changes without overwriting the classic editor.
use super::*;

// All square mutations hold SharedEngine::square_edit. The driver and telemetry
// threads never acquire it, even while preparing a new background.
pub(super) fn commit_studio(e: &SharedEngine, cfg: FrontConfig, entering: bool) -> Result<()> {
    let mut next = e.config.lock().clone();
    if !entering && !next.studio {
        return Err("请先切换到自由布局".into());
    }
    if !cfg.square {
        return Err("方案与目标屏幕不匹配".into());
    }
    next.studio = true;
    next.pushing = cfg.enabled;
    next.sleep_off = cfg.sleep_off;
    let _lock = e.square.editing.lock();
    e.square.apply_locked(cfg, entering, |layout| {
        projects::commit_square(
            &crate::config_file_path(),
            &serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?,
            &serde_json::to_vec_pretty(layout).map_err(|e| e.to_string())?,
        )
    })?;
    let mut display = e.config.lock();
    if entering {
        e.compositor.lock().retain_first_frame();
    }
    *display = next;
    e.changed_classic();
    *e.config_warning.lock() = None;
    Ok(())
}

pub(crate) fn toggle_square_studio(e: &SharedEngine, active: bool) -> Result<()> {
    let mut cfg = e.square.scene.lock().status.cfg.clone();
    cfg.enabled = active;
    commit_studio(e, cfg, false)
}
