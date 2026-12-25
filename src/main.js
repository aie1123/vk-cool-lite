import { invoke } from '@tauri-apps/api/core';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import { open } from '@tauri-apps/plugin-dialog';
import { classicEditor } from './classic.js';
import { editReadings } from './sources.js';
import { initFront, isFrontPage, frontDrop, deviceBadge } from './vk03.js';
import { initAutostart } from './startup.js';

import { initWorkbench } from './workbench.js';
initWorkbench();
initAutostart();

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
let confirmed;
function outputState() {
  pushToggle.checked=state.pushing;
  pushStateLabel.textContent=state.pushing?'暂停输出':'恢复输出';
  pushToggle.parentElement.classList.toggle('off',!state.pushing);
}
function classicStatus(snap) {
  const sent = snap.config.pushing && snap.device.connected && snap.sent_revision && snap.sent_revision===snap.revision;
  cacheMeta.textContent = !snap.config.pushing ? '仅编辑' : sent ? '已推送' : '等待推送';
  if (!isFrontPage()) document.getElementById('mode-state').textContent='经典表盘 · 无触摸';
}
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
const driverBtn = document.getElementById('driver-btn');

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
  syncText.textContent = syncText.title = msg;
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

  setLiveVal(valCpuTemp, t.cpu_temp != null ? `${t.cpu_temp}°C` : '--°C', t.cpu_temp != null);
  valCpuTemp.title = t.cpu_temp_note || '';
  driverBtn.hidden = t.cpu_temp != null || t.cpu_temp_action !== 'install_pawnio';

  setLiveVal(valCpuPower, t.cpu_power_w != null ? `${t.cpu_power_w}W` : '--W', t.cpu_power_w != null);
  setLiveVal(valCpuFreq, `${t.cpu_freq_ghz?.toFixed(2) ?? '--'} GHz`, t.cpu_freq_ghz != null);
  setLiveVal(valGpuTemp, t.gpu_temp != null ? `${t.gpu_temp}°C` : '--°C', t.gpu_temp != null);
  setLiveVal(valGpuUsage, t.gpu_usage != null ? `${t.gpu_usage}%` : '--%', t.gpu_usage != null);
  setLiveVal(valGpuPower, t.gpu_power_w != null ? `${t.gpu_power_w}W` : '--W', t.gpu_power_w != null);
  setLiveVal(valGpuFreq, `${t.gpu_freq_mhz ?? '--'} MHz`, t.gpu_freq_mhz != null);

  editor.refresh();
}

function renderDevice(dev) {
  lastDevice = dev;
  const tab = document.getElementById('tab-cooler');
  tab.textContent = dev.device_name || '374A:A005';
  tab.classList.toggle('live', dev.connected && state.pushing);
  tab.title = tab.textContent + ' · 480×480 · 374A:A005';
  // The classic poll also updates the inactive cooler tab while editing the other LCD.
  if (!isFrontPage()) deviceBadge(tab.textContent, state.pushing, dev.connected, state.pushing && dev.error);
  stageMeta.title='';
  if (dev.error && state.pushing) {
    stageMeta.textContent = stageMeta.title = dev.error;
  } else if (dev.connected) {
    const isStatic = state.fps === 0 || state.media_kind === 'builtin' || state.media_kind === 'image';
    stageMeta.textContent = !state.pushing ? '已暂停' : isStatic ? '实时监控' : `${state.fps} FPS`;
  } else {
    stageMeta.textContent = dev.error || '设备未连接';
  }
}

function syncUi() {
  brightnessRange.value = state.brightness;
  brightnessVal.textContent = `${state.brightness}%`;
  document.getElementById('cooler-sleep').checked = state.sleep_off;
  outputState();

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
        confirmed=structuredClone(snap.config);
        if (mySeq !== syncSeq) return;
        if (!editor.busy()) Object.assign(state, snap.config);
        classicStatus(snap);
        renderTelemetry(snap.telemetry);
        renderDevice(snap.device);
        syncPreviewLoopState();
        setSyncState('', '已同步');
      } catch (err) {
        if (mySeq !== syncSeq) return;
        if (confirmed) {
          Object.assign(state,structuredClone(confirmed));
          syncUi();
        }
        setSyncState('error', '未保存 · '+err);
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
  outputState();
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

// Installing the optional driver is still a separate, explicit user action.
driverBtn.addEventListener('click', async () => {
  setSyncState('busy', '正在启动内置 PawnIO 驱动安装...');
  try {
    await invoke('install_pawnio');
    setSyncState('', '安装完成后温度将自动显示');
  } catch (err) {
    setSyncState('error', String(err));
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
window.addEventListener('focus', syncPreviewLoopState);
window.addEventListener('blur', syncPreviewLoopState);
document.addEventListener('visibilitychange', syncPreviewLoopState);

async function poll() {
  try {
    const snap = await invoke('get_state');
    if (!syncTimer) {
      const playbackChanged=state.pushing!==snap.config.pushing;
      state.pushing = snap.config.pushing;
      if (confirmed) confirmed.pushing = state.pushing;
      outputState();
      if (!isFrontPage() && !editor.busy() && snap.config.media_kind &&
          (snap.config.media_kind!==state.media_kind || snap.config.media_path!==state.media_path)) {
        Object.assign(state,snap.config);
        confirmed=structuredClone(state);
        syncUi();
      } else if (playbackChanged) syncPreviewLoopState();
    }

    classicStatus(snap);
    renderTelemetry(snap.telemetry);
    renderDevice(snap.device);
  } catch (_) {}
}

(async () => {
  try {
    const snap = await invoke('get_state');
    Object.assign(state, snap.config);
    confirmed=structuredClone(state);
    classicStatus(snap);
    lastTelemetry = snap.telemetry;
    lastDevice = snap.device;
    syncUi();
  } catch (_) {
    syncUi();
  }
  initFront(state.studio, finishClassic, async () => {
    syncPreviewLoopState();
    if (!isFrontPage()) {
      const snap = await invoke('get_state');
      Object.assign(state, snap.config);
      confirmed=structuredClone(state);
      classicStatus(snap);
      lastDevice = snap.device;
      lastTelemetry = snap.telemetry;
      syncUi();
    }
  });
  setInterval(poll, 1000);
})();
