import { invoke } from '@tauri-apps/api/core';

const byId = id => document.getElementById(id);
const ctx = byId('panel').getContext('2d', { alpha: false, willReadFrequently: true });
const connect = byId('connect');
const probe = byId('probe');
const file = byId('file');
let mode = 'metrics';
let image;
let active = false;
let busy = false;
let pending = false;
let readings = {};

function text(value, x, y, size, color, weight = 600) {
  ctx.font = weight + ' ' + size + 'px "Segoe UI", sans-serif';
  ctx.fillStyle = color;
  ctx.fillText(value, x, y);
}

function drawMetrics(t) {
  ctx.fillStyle = '#0c1523';
  ctx.fillRect(0, 0, 960, 360);
  ctx.fillStyle = '#244057';
  ctx.fillRect(36, 88, 888, 1);
  text('SYSTEM', 36, 56, 25, '#f0f6ff', 700);
  text(t.date_str || '', 636, 55, 21, '#a0b6cc');
  text(t.clock_sec || '--:--:--', 790, 59, 34, '#f4f9ff');
  const value = (n, suffix) => n == null ? '—' : n + suffix;
  const gauges = [
    ['CPU', t.cpu_usage, value(t.cpu_temp, '°C'),
      t.cpu_power_w == null ? value(t.cpu_freq_ghz?.toFixed(2), ' GHz') : value(t.cpu_power_w, ' W'), '#62e8bd'],
    ['GPU', t.gpu_usage, value(t.gpu_temp, '°C'), value(t.gpu_power_w, ' W'), '#7ebaff'],
    ['RAM', t.ram_usage, 'MEMORY', '', '#cfacff'],
  ];
  gauges.forEach(([name, amount, left, right, accent], i) => {
    const x = 36 + i * 308;
    text(name, x, 145, 28, accent, 700);
    const n = amount ?? '—';
    text(n, x - 3, 242, 96, '#f4f9ff', 650);
    const offset = ctx.measureText(String(n)).width;
    text('%', x + offset + 6, 240, 38, accent);
    ctx.fillStyle = '#243449';
    ctx.fillRect(x, 268, 272, 9);
    ctx.fillStyle = accent;
    ctx.fillRect(x, 268, 272 * Math.min(100, Math.max(0, amount || 0)) / 100, 9);
    text(left, x, 325, 24, '#bdd0e2');
    if (right) {
      ctx.textAlign = 'right';
      text(right, x + 272, 325, 24, '#bdd0e2');
      ctx.textAlign = 'left';
    }
  });
}

function draw() {
  if (mode === 'metrics') return drawMetrics(readings);
  if (mode === 'pattern') {
    ['#e61e1e', '#1edc1e', '#1e1eeb'].forEach((color, i) => {
      ctx.fillStyle = color;
      ctx.fillRect(i * 320, 0, 320, 360);
    });
    ctx.fillStyle = 'white';
    ctx.fillRect(0, 0, 960, 24);
    return;
  }
  const scale = Math.max(960 / image.width, 360 / image.height);
  const w = image.width * scale, h = image.height * scale;
  ctx.fillStyle = 'black';
  ctx.fillRect(0, 0, 960, 360);
  ctx.drawImage(image, (960 - w) / 2, (360 - h) / 2, w, h);
}

function message(value, error = false) {
  byId('message').textContent = value;
  byId('message').classList.toggle('error', error);
}

function status() {
  connect.textContent = active ? '停止并释放' : '连接前屏';
  connect.classList.toggle('active', active);
  probe.disabled = active || busy;
  byId('state').textContent = active ? '已推送' : '离线预览';
  byId('state').classList.toggle('on', active);
}

async function task(fn) {
  if (busy) return;
  busy = true;
  connect.disabled = probe.disabled = true;
  try {
    await fn();
  } catch (err) {
    if (active) await invoke('vk03_control', { action: 'stop' }).catch(() => {});
    active = false;
    message(String(err), true);
  } finally {
    busy = false;
    connect.disabled = false;
    status();
    if (pending) {
      pending = false;
      if (active) await task(() => send());
    }
  }
}

async function send(start = false) {
  const pixels = ctx.getImageData(0, 0, 960, 360).data;
  await invoke('vk03_frame', new Uint8Array(pixels.buffer), {
    headers: { 'x-vk03-start': start ? '1' : '0' },
  });
}

function choose(next) {
  mode = next;
  for (const b of document.querySelectorAll('nav button')) {
    b.setAttribute('aria-pressed', String(b.id === next));
  }
  draw();
  message(mode === 'pattern' ? '白条在上，从左到右为红、绿、蓝。' :
    mode === 'picture' ? '居中裁切至 960 × 360。' : '每秒更新一次，缺少传感器读数时显示横线。');
  if (busy) pending = true;
  else if (active) task(() => send());
}
byId('metrics').onclick = () => choose('metrics');
byId('pattern').onclick = () => choose('pattern');
byId('picture').onclick = () => file.click();
file.onchange = async () => {
  const source = file.files[0];
  if (!source) return;
  file.value = '';
  try {
    const bitmap = await createImageBitmap(source);
    image?.close();
    image = bitmap;
    choose('picture');
  } catch {
    message('图片无法读取，请使用 PNG、JPEG、BMP 或 WebP。', true);
  }
};
probe.onclick = () => task(async () => {
  message('正在核对接口、芯片与端口…');
  message(await invoke('vk03_control', { action: 'probe' }));
});
connect.onclick = () => task(async () => {
  if (active) {
    message(await invoke('vk03_control', { action: 'stop' }));
    active = false;
    return;
  }
  message('正在校验前屏并发送首帧…');
  await send(true);
  active = true;
  message('首帧已发送。请目视确认画面与预览一致。');
});
async function refresh() {
  if (mode !== 'metrics' || busy) return;
  try {
    const fresh = await invoke('vk03_telemetry');
    if (mode !== 'metrics' || busy) return;
    readings = fresh;
    draw();
    if (active) await task(() => send());
  } catch (err) {
    message(String(err), true);
  }
}
async function initialize() {
  draw();
  await task(async () => {
    const live = await invoke('vk03_launch');
    readings = await invoke('vk03_telemetry');
    draw();
    if (live) {
      await send(true);
      active = true;
      message('实时监控已连接。每秒刷新，关闭窗口会释放前屏。');
    }
  });
  setInterval(refresh, 1000);
}
initialize();
