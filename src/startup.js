import { invoke } from '@tauri-apps/api/core';

// One Windows preference for the whole process. Never saved in either screen's layout.
export function initAutostart() {
  const button = document.getElementById('autostart');
  const dialog = document.getElementById('startup-dialog');
  const hint = '登录 Windows 时以管理员权限启动到托盘，恢复两块屏各自的显示状态';
  const repair = '自启任务的路径或设置已变化。更新后将使用当前程序，' + hint + '。';
  let state, busy = false, error = '';

  function explain() {
    const stale = state === 'repair' && !error;
    dialog.querySelector('p').textContent = error || repair;
    dialog.querySelector('[value="remove"]').hidden = !stale;
    const action = dialog.querySelector('button:last-child');
    action.value = stale ? 'repair' : 'retry';
    action.textContent = stale ? '更新自启' : '重新读取';
    dialog.returnValue = 'cancel';
    dialog.showModal();
  }

  async function update(enabled = null) {
    if (busy || dialog.open) return;
    busy = button.disabled = true;
    try {
      state = await invoke('autostart', { enabled });
      error = '';
    } catch (err) {
      error = String(err);
      if (enabled !== null) {
        // A registration may have succeeded even if the subsequent read failed.
        state = await invoke('autostart', { enabled: null }).catch(() => null);
        explain();
      } else {
        state = null;
      }
    } finally {
      button.setAttribute('aria-checked', String(state === 'on'));
      button.toggleAttribute('data-warning', !state || state === 'repair');
      button.title = !state ? error : state === 'repair' ? repair : hint;
      busy = button.disabled = false;
    }
  }

  button.onclick = () => (!state || state === 'repair') ? explain() : update(state !== 'on');
  dialog.onclose = () => {
    if (dialog.returnValue === 'repair') update(true);
    if (dialog.returnValue === 'remove') update(false);
    if (dialog.returnValue === 'retry') update();
  };
  window.addEventListener('focus', () => update());
  update();
}
