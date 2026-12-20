import { invoke } from '@tauri-apps/api/core';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import { open } from '@tauri-apps/plugin-dialog';
import { classicEditor } from './classic.js';
import { editReadings } from './sources.js';
import { initFront, isFrontPage, frontDrop } from './vk03.js';

const state = {
  media_kind: 'builtin',
  builtin_theme: 'glacier',
  media_path: null,
  fps: 24,
  brightness: 88,
  pushing: true,
  sleep_off: false,
  studio: false,
  swap_rb: false,
  show_cpu_temp: true,
  show_cpu_usage: true,
  show_cpu_power: false,
  show_cpu_freq: false,
  show_gpu_temp: true,
  show_gpu_usage: false,
  show_gpu_power: false,
  show_gpu_freq: false,
  show_ram_usage: false,
  show_clock: true,
};

let lastTelemetry = {
  cpu_usage: 0,
  cpu_temp: null,
  cpu_power_w: null,
  cpu_freq_ghz: null,
  cpu_temp_note: null,
  gpu_temp: null,
  gpu_usage: null,
  gpu_power_w: null,
  gpu_freq_mhz: null,
  ram_usage: 0,
  clock: '--:--',
  clock_sec: '--:--:--',
  hour: 10,
  minute: 10,
  second: 30,
  date_str: '---',
};
let lastDevice = { connected: false, device_name: '374A:A005', resolution: '480x480', error: null };
let syncTimer = null;
let syncSeq = 0;
let classicSaving = Promise.resolve();
let pendingClassic;
async function finishClassic() {
  if (pendingClassic) {
    clearTimeout(syncTimer);
    pendingClassic();
  }
  await classicSaving;
}

// Elements
const syncStatus = document.getElementById('sync-status');
const syncText = document.getElementById('sync-text');
const devLed = document.getElementById('dev-led');
const devText = document.getElementById('dev-text');
const stageMeta = document.getElementById('stage-meta');
const cacheMeta = document.getElementById('cache-meta');

const editor = classicEditor(state, () => scheduleApply(0, '保存控件…'),
  () => !isFrontPage(), message => setSyncState('error',message));

const brightnessRange = document.getElementById('brightness-range');
const brightnessVal = document.getElementById('brightness-val');
const pushToggle = document.getElementById('push-toggle');
const pushStateLabel = document.getElementById('push-state-label');

const dropzone = document.getElementById('dropzone');
const kindChip = document.getElementById('kind-chip');
const fileLabel = document.getElementById('file-label');
const adminBtn = document.getElementById('admin-btn');

const valClock = document.getElementById('val-clock');
const valCpuUsage = document.getElementById('val-cpu-usage');
const valCpuTemp = document.getElementById('val-cpu-temp');
const valCpuPower = document.getElementById('val-cpu-power');
const valCpuFreq = document.getElementById('val-cpu-freq');
const valGpuTemp = document.getElementById('val-gpu-temp');
const valGpuUsage = document.getElementById('val-gpu-usage');
const valGpuPower = document.getElementById('val-gpu-power');
const valGpuFreq = document.getElementById('val-gpu-freq');
const valRamUsage = document.getElementById('val-ram-usage');

const swClock = document.getElementById('sw-clock');
const swCpuUsage = document.getElementById('sw-cpu-usage');
const swCpuTemp = document.getElementById('sw-cpu-temp');
const swCpuPower = document.getElementById('sw-cpu-power');
const swCpuFreq = document.getElementById('sw-cpu-freq');
const swGpuTemp = document.getElementById('sw-gpu-temp');
const swGpuUsage = document.getElementById('sw-gpu-usage');
const swGpuPower = document.getElementById('sw-gpu-power');
const swGpuFreq = document.getElementById('sw-gpu-freq');
const swRamUsage = document.getElementById('sw-ram-usage');
const swSwapRb = document.getElementById('sw-swap-rb');

function detectKindByExt(path) {
  const ext = (path.split('.').pop() || '').toLowerCase();
  if (ext === 'gif') return 'gif';
  if (['png', 'jpg', 'jpeg', 'webp', 'bmp'].includes(ext)) return 'image';
  return 'video';
}

function setSyncState(mode, msg) {
  syncStatus.className = `sync-status ${mode}`;
  syncText.textContent = msg;
}

let currentUiScale = 1;

function updateViewportScale() {
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  // Keep the desktop controls readable on large displays.
  const target = Math.min(vw / 1160, vh / 700);
  const scale = target > 1.05 ? Math.min(3.2, Math.round(target * 100) / 100) : 1;
  if (scale !== currentUiScale) {
    currentUiScale = scale;
    document.documentElement.style.setProperty('--ui-scale', String(scale));
  }
}

let previewRafId = null;
let previewLastDrawMs = 0;
let previewActiveFps = 0;

function stopVideoPreviewLoop() {
  if (previewRafId !== null) {
    cancelAnimationFrame(previewRafId);
    previewRafId = null;
  }
  previewActiveFps = 0;
}

function previewRafTick(now) {
  previewRafId = null;
  const targetFps = Math.max(1, Math.min(15, state.fps || 0));
  const intervalMs = 1000 / targetFps;
  if (now - previewLastDrawMs >= intervalMs - 1.5) {
    previewLastDrawMs = now;
    editor.preview();
  }
  if (previewActiveFps > 0) {
    previewRafId = requestAnimationFrame(previewRafTick);
  }
}

function syncPreviewLoopState() {
  const needsAnimated =
    (state.media_kind === 'video' || state.media_kind === 'gif') &&
    state.media_path &&
    state.pushing &&
    state.fps > 0;
  const activeWindow = !isFrontPage() && document.visibilityState === 'visible' && document.hasFocus();

  if (needsAnimated && activeWindow) {
    const targetFps = Math.max(1, Math.min(15, state.fps));
    if (previewActiveFps !== targetFps || previewRafId === null) {
      stopVideoPreviewLoop();
      previewActiveFps = targetFps;
      previewLastDrawMs = 0;
      previewRafId = requestAnimationFrame(previewRafTick);
    }
  } else {
    stopVideoPreviewLoop();
  }
}

function setLiveVal(el, text, ok) {
  el.textContent = text;
  el.className = ok ? 'live-val' : 'live-val muted';
}

function renderTelemetry(t) {
  lastTelemetry = t;
  valClock.textContent = t.clock || '--:--';
  valCpuUsage.textContent = `${t.cpu_usage ?? '--'}%`;
  valRamUsage.textContent = `${t.ram_usage ?? '--'}%`;

  if (t.cpu_temp != null) {
    setLiveVal(valCpuTemp, `${t.cpu_temp}°C`, true);
    adminBtn.style.display = 'none';
  } else {
    setLiveVal(valCpuTemp, '--°C', false);
    if (t.cpu_temp_action === 'install_pawnio') {
      adminBtn.textContent = '装驱动';
      adminBtn.title = '一键安装内置的微软签名 PawnIO 驱动以直读 CPU 温度与功耗';
      adminBtn.dataset.action = 'install_pawnio';
      adminBtn.style.display = 'inline-block';
    } else if (t.cpu_temp_action === 'relaunch_admin') {
      adminBtn.textContent = '提权';
      adminBtn.title = '以管理员身份重启以读取 CPU 温度与功耗传感器';
      adminBtn.dataset.action = 'relaunch_admin';
      adminBtn.style.display = 'inline-block';
    } else {
      adminBtn.style.display = 'none';
    }
  }

  setLiveVal(valCpuPower, t.cpu_power_w != null ? `${t.cpu_power_w}W` : '--W', t.cpu_power_w != null);
  setLiveVal(valCpuFreq, t.cpu_freq_ghz != null ? `${t.cpu_freq_ghz.toFixed(2)}G` : '--G', t.cpu_freq_ghz != null);
  setLiveVal(valGpuTemp, t.gpu_temp != null ? `${t.gpu_temp}°C` : '--°C', t.gpu_temp != null);
  setLiveVal(valGpuUsage, t.gpu_usage != null ? `${t.gpu_usage}%` : '--%', t.gpu_usage != null);
  setLiveVal(valGpuPower, t.gpu_power_w != null ? `${t.gpu_power_w}W` : '--W', t.gpu_power_w != null);
  setLiveVal(valGpuFreq, t.gpu_freq_mhz != null ? `${t.gpu_freq_mhz}M` : '--M', t.gpu_freq_mhz != null);

  editor.refresh();
}

function renderDevice(dev) {
  lastDevice = dev;
  const tab = document.getElementById('tab-cooler');
  tab.textContent = dev.device_name || '374A:A005';
  tab.classList.toggle('live', dev.connected && state.pushing);
  tab.title = tab.textContent + ' · 480×480 · 374A:A005';
  if (dev.connected) {
    devLed.className = 'dev-led on';
    devText.textContent = `${dev.device_name} 已连接`;
    const isStatic = state.fps === 0 || state.media_kind === 'builtin' || state.media_kind === 'image';
    stageMeta.textContent = !state.pushing ? '已暂停' : isStatic ? 'STATIC' : `${state.fps} FPS`;
  } else {
    devLed.className = 'dev-led off';
    devText.textContent = !state.pushing ? `${tab.textContent} 已暂停` : dev.error ? `未连接 (${dev.error})` : '未连接';
    stageMeta.textContent = 'OFFLINE';
  }
}

function syncUi() {
  brightnessRange.value = state.brightness;
  brightnessVal.textContent = `${state.brightness}%`;
  document.getElementById('cooler-sleep').checked = state.sleep_off;
  pushToggle.checked = state.pushing;
  pushStateLabel.textContent = state.pushing ? '推流中' : '已暂停';

  swClock.checked = state.show_clock;
  swCpuUsage.checked = state.show_cpu_usage;
  swCpuTemp.checked = state.show_cpu_temp;
  swCpuPower.checked = Boolean(state.show_cpu_power);
  swCpuFreq.checked = Boolean(state.show_cpu_freq);
  swGpuTemp.checked = state.show_gpu_temp;
  swGpuUsage.checked = state.show_gpu_usage;
  swGpuPower.checked = Boolean(state.show_gpu_power);
  swGpuFreq.checked = Boolean(state.show_gpu_freq);
  swRamUsage.checked = Boolean(state.show_ram_usage);
  swSwapRb.checked = state.swap_rb;

  document.querySelectorAll('#fps-seg .seg-btn').forEach((btn) => {
    btn.classList.toggle('active', Number(btn.dataset.fps) === state.fps);
  });

  document.querySelectorAll('#theme-grid .theme-btn').forEach((btn) => {
    btn.classList.toggle(
      'active',
      state.media_kind === 'builtin' && btn.dataset.theme === state.builtin_theme
    );
  });

  kindChip.textContent = state.media_kind.toUpperCase();
  if (state.media_kind === 'builtin' || !state.media_path) {
    fileLabel.textContent = '拖入或选择 MP4 / GIF / PNG / JPG';
  } else {
    const parts = state.media_path.split(/[/\\]/);
    fileLabel.textContent = parts[parts.length - 1] || state.media_path;
  }

  syncPreviewLoopState();
  renderTelemetry(lastTelemetry);
  renderDevice(lastDevice);
}

/**
 * Push config to Rust backend with explicit in-flight state & debounce support.
 */
function scheduleApply(delayMs = 0, busyMsg = '同步中...') {
  if (syncTimer) clearTimeout(syncTimer);
  const newConfig = structuredClone(state);
  const mySeq = ++syncSeq;
  pendingClassic = () => {
    pendingClassic = null;
    classicSaving = classicSaving.then(async () => {
      if (mySeq !== syncSeq) return;
      setSyncState('busy', busyMsg);
      try {
        const snap = await invoke('apply_config', { newConfig });
        if (mySeq !== syncSeq) return;
        if (!editor.busy()) Object.assign(state, snap.config);
        cacheMeta.textContent = `缓存 ${snap.cached_frames} 帧`;
        renderTelemetry(snap.telemetry);
        renderDevice(snap.device);
        syncPreviewLoopState();
        setSyncState('', '已同步');
      } catch (err) {
        if (mySeq !== syncSeq) return;
        setSyncState('error', `失败: ${err}`);
      } finally {
        if (mySeq === syncSeq) syncTimer = null;
      }
    });
  };
  syncTimer = setTimeout(pendingClassic, delayMs);
}

document.getElementById('classic-sources').onclick = () => {
  editReadings({sources:state.sources}, ({sources}) => {
    state.sources = sources;
    scheduleApply(0, '同步数据源…');
  });
};

function selectLocalFile(path) {
  state.media_path = path;
  state.media_kind = detectKindByExt(path);
  syncUi();
  const msg = state.media_kind === 'video' ? '正在解码视频帧...' : '正在加载媒体...';
  scheduleApply(0, msg);
}

// Theme buttons
document.querySelectorAll('#theme-grid .theme-btn').forEach((btn) => {
  btn.addEventListener('click', () => {
    state.media_kind = 'builtin';
    state.media_path = null;
    state.builtin_theme = btn.dataset.theme;
    syncUi();
    scheduleApply(0, '切换主题中...');
  });
});

// FPS pills
document.querySelectorAll('#fps-seg .seg-btn').forEach((btn) => {
  btn.addEventListener('click', () => {
    state.fps = Number(btn.dataset.fps);
    syncUi();
    const msg = state.media_kind === 'video' ? '正在重新采样帧率...' : '同步中...';
    scheduleApply(0, msg);
  });
});

// Brightness slider (instant preview + 120ms debounced USB push)
brightnessRange.addEventListener('input', () => {
  state.brightness = Number(brightnessRange.value);
  brightnessVal.textContent = `${state.brightness}%`;
  editor.refresh();
  scheduleApply(120, '同步亮度...');
});

document.getElementById('cooler-sleep').onchange = e => {
  state.sleep_off = e.target.checked;
  scheduleApply();
};

// Push live toggle
pushToggle.addEventListener('change', () => {
  state.pushing = pushToggle.checked;
  pushStateLabel.textContent = state.pushing ? '推流中' : '已暂停';
  renderDevice(lastDevice);
  syncPreviewLoopState();
  scheduleApply(0, state.pushing ? '恢复推流...' : '暂停推流...');
});

// Telemetry toggles (instant preview + instant push)
[
  [swClock, 'show_clock'],
  [swCpuUsage, 'show_cpu_usage'],
  [swCpuTemp, 'show_cpu_temp'],
  [swCpuPower, 'show_cpu_power'],
  [swCpuFreq, 'show_cpu_freq'],
  [swGpuTemp, 'show_gpu_temp'],
  [swGpuUsage, 'show_gpu_usage'],
  [swGpuPower, 'show_gpu_power'],
  [swGpuFreq, 'show_gpu_freq'],
  [swRamUsage, 'show_ram_usage'],
  [swSwapRb, 'swap_rb'],
].forEach(([el, key]) => {
  el.addEventListener('change', () => {
    state[key] = el.checked;
    renderTelemetry(lastTelemetry);
    scheduleApply(0, '同步叠加项...');
  });
});

// File picker
dropzone.addEventListener('click', async () => {
  const selected = await open({
    multiple: false,
    filters: [
      {
        name: 'Media (Video / GIF / Image)',
        extensions: ['mp4', 'mov', 'mkv', 'webm', 'avi', 'gif', 'png', 'jpg', 'jpeg', 'webp', 'bmp'],
      },
    ],
  });
  if (typeof selected === 'string') {
    selectLocalFile(selected);
  }
});

// Install PawnIO driver or elevate to read CPU Temp
adminBtn.addEventListener('click', async () => {
  const action = adminBtn.dataset.action || 'relaunch_admin';
  if (action === 'install_pawnio') {
    setSyncState('busy', '正在启动内置 PawnIO 驱动安装...');
    try {
      await invoke('install_pawnio');
      setSyncState('', '安装完成后温度将自动显示');
    } catch (err) {
      setSyncState('error', `${err}`);
    }
  } else {
    setSyncState('busy', '请求管理员授权...');
    try {
      await invoke('relaunch_admin');
    } catch (err) {
      setSyncState('error', `${err}`);
    }
  }
});

// Native Tauri drag-and-drop
try {
  const appWin = getCurrentWebviewWindow();
  appWin.onDragDropEvent((event) => {
    if (editor.busy() || document.querySelector('dialog[open]')) return;
    if (isFrontPage()) {
      if (event.payload.type === 'drop' && event.payload.paths?.length) frontDrop(event.payload.paths[0]);
      return;
    }
    if (event.payload.type === 'enter' || event.payload.type === 'over') {
      dropzone.classList.add('dragover');
    } else if (event.payload.type === 'leave') {
      dropzone.classList.remove('dragover');
    } else if (event.payload.type === 'drop') {
      dropzone.classList.remove('dragover');
      const paths = event.payload.paths;
      if (paths && paths.length > 0) {
        selectLocalFile(paths[0]);
      }
    }
  });
} catch (_) {}

// The canvas stays at the panel’s native resolution at every window size.
window.addEventListener('resize', updateViewportScale);
window.addEventListener('focus', syncPreviewLoopState);
window.addEventListener('blur', syncPreviewLoopState);
document.addEventListener('visibilitychange', syncPreviewLoopState);
updateViewportScale();

async function poll() {
  try {
    const snap = await invoke('get_state');
    if (!syncTimer) {
      state.pushing = snap.config.pushing;
      pushToggle.checked = state.pushing;
      pushStateLabel.textContent = state.pushing ? '推流中' : '已暂停';
    }

    cacheMeta.textContent = `缓存 ${snap.cached_frames} 帧`;
    renderTelemetry(snap.telemetry);
    renderDevice(snap.device);
  } catch (_) {}
}

(async () => {
  try {
    const snap = await invoke('get_state');
    Object.assign(state, snap.config);
    cacheMeta.textContent = `缓存 ${snap.cached_frames} 帧`;
    lastTelemetry = snap.telemetry;
    lastDevice = snap.device;
    syncUi();
  } catch (_) {
    syncUi();
  }
  initFront(state.studio, finishClassic, async () => {
    updateViewportScale();
    syncPreviewLoopState();
    if (isFrontPage()) editor.close();
    else {
      const snap = await invoke('get_state');
      Object.assign(state, snap.config);
      lastDevice = snap.device;
      lastTelemetry = snap.telemetry;
      syncUi();
    }
  });
  setInterval(poll, 1000);
})();
