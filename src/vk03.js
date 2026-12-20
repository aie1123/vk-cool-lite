import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import './vk03.css';

const id = key => document.getElementById('front-' + key);
const label = {
  cpu_usage: 'CPU 占用', cpu_temp: 'CPU 温度', cpu_power: 'CPU 功耗', cpu_freq: 'CPU 频率',
  gpu_usage: 'GPU 占用', gpu_temp: 'GPU 温度', gpu_power: 'GPU 功耗', gpu_freq: 'GPU 频率',
  ram_usage: '内存占用', clock: '时钟', date: '日期',
};
const hex = rgb => '#' + rgb.map(v => v.toString(16).padStart(2, '0')).join('');
const rgb = hex => hex.slice(1).match(/../g).map(v => parseInt(v, 16));
const clamp = (value, min, max) => Math.max(min, Math.min(max, Math.round(value)));
const page = id('page');
const cooler = document.getElementById('cooler-page');
const frontTab = document.getElementById('tab-front');
const coolerTab = document.getElementById('tab-cooler');
let cfg, selected = 0, drag, loading = false, drawing = false, serial = 0;
let saving = Promise.resolve();
export const isFrontPage = () => !page.hidden;

function note(text, error = false) {
  id('save').textContent = String(text);
  id('save').classList.toggle('error', error);
}

async function preview() {
  if (!isFrontPage() || document.hidden || drawing) return;
  drawing = true;
  try {
    const bytes = await invoke('front_preview');
    const data = new ImageData(new Uint8ClampedArray(bytes), 960, 360);
    id('canvas').getContext('2d').putImageData(data, 0, 0);
  } finally { drawing = false; }
}

function status(s) {
  const live = s.connected && s.cfg.enabled;
  id('indicator').textContent = s.error ? '前屏异常' : live ? '前屏已连接' : s.cfg.enabled ? '前屏连接中' : '前屏已暂停';
  id('indicator').className = s.error ? 'error' : live ? 'on' : '';
  id('info').textContent = s.error || (live ? '已发送 ' + s.frames + ' 帧' : '仅编辑机箱前屏 · 水冷屏独立运行');
  id('info').title = id('info').textContent;
  id('toggle').textContent = s.cfg.enabled ? '暂停前屏' : '启用前屏';
  id('toggle').classList.toggle('on', s.cfg.enabled);
  id('toggle').disabled = false;
}

async function poll() {
  if (loading) return;
  const seq = serial;
  try {
    const s = await invoke('front_status');
    if (seq !== serial || loading) return;
    cfg.enabled = s.cfg.enabled;
    status(s);
    await preview();
  } catch (err) { note(err, true); }
}

function save() {
  const seq = ++serial;
  const copy = structuredClone(cfg);
  loading = true;
  id('toggle').disabled = true;
  note('正在保存…');
  saving = saving.then(async () => {
    if (seq !== serial) return;
    try {
      await invoke('front_apply', { cfg: copy });
      if (seq === serial) note('已保存');
    } catch (err) {
      if (seq === serial) {
        note(err, true);
        cfg = (await invoke('front_status')).cfg;
        controls();
      }
    } finally {
      if (seq === serial) { loading = false; await poll(); }
    }
  }).catch(err => note(err, true));
}

function handles() {
  const box = id('handles');
  box.replaceChildren();
  cfg.widgets.forEach((w, index) => {
    const handle = document.createElement('button');
    const simple = ['clock', 'date'].includes(w.metric);
    const width = Math.min(960 - w.x, w.size * (simple ? 3.9 : 3.1));
    const height = Math.min(360 - w.y, w.size + (simple ? 0 : Math.max(16, Math.floor(w.size / 3)) + 2));
    Object.assign(handle.style, { left: w.x / 9.6 + '%', top: w.y / 3.6 + '%',
      width: width / 9.6 + '%', height: height / 3.6 + '%' });
    handle.title = label[w.metric];
    handle.classList.toggle('selected', index === selected);
    handle.onpointerdown = e => {
      if (e.button !== 0) return;
      handle.setPointerCapture(e.pointerId);
      drag = { x: w.x, y: w.y, px: e.clientX, py: e.clientY };
      selected = index;
      box.querySelector('.selected')?.classList.remove('selected');
      handle.classList.add('selected');
      fields();
    };
    handle.onpointermove = e => {
      if (!drag || !handle.hasPointerCapture(e.pointerId)) return;
      const r = box.getBoundingClientRect();
      w.x = clamp(drag.x + (e.clientX - drag.px) * 960 / r.width, 0, 959);
      w.y = clamp(drag.y + (e.clientY - drag.py) * 360 / r.height, 0, 359);
      handle.style.left = w.x / 9.6 + '%';
      handle.style.top = w.y / 3.6 + '%';
      id('x').value = w.x;
      id('y').value = w.y;
    };
    handle.onlostpointercapture = () => {
      if (!drag) return;
      const moved = w.x !== drag.x || w.y !== drag.y;
      drag = null;
      if (moved) { handles(); save(); }
    };
    box.append(handle);
  });
}

function fields() {
  const w = cfg.widgets[selected];
  id('widget').hidden = !w;
  id('remove').disabled = !w;
  id('select').disabled = !w;
  id('select').selectedIndex = selected;
  if (w) {
    for (const key of ['x', 'y', 'metric', 'size']) id(key).value = w[key];
    id('color').value = hex(w.color);
  }
}

function controls() {
  if (selected >= cfg.widgets.length) selected = Math.max(0, cfg.widgets.length - 1);
  id('select').replaceChildren(...cfg.widgets.map((w, i) => new Option((i + 1) + ' · ' + label[w.metric], i)));
  id('add').disabled = cfg.widgets.length >= 24;
  id('bg').value = hex(cfg.color);
  id('brightness').value = cfg.brightness;
  id('level').textContent = cfg.brightness + '%';
  id('name').textContent = cfg.background?.split(/[/\\]/).pop() || '纯色背景';
  fields();
  handles();
}

export function frontDrop(path) {
  if (!cfg || !path) return;
  if (!/\.(png|jpe?g|webp|bmp)$/i.test(path)) return note('仅接受 PNG、JPEG、WebP 或 BMP 图片', true);
  cfg.background = path;
  controls();
  save();
}

export async function initFront(onChange) {
  function show(front) {
    page.hidden = !front;
    cooler.hidden = front;
    frontTab.setAttribute('aria-pressed', String(front));
    coolerTab.setAttribute('aria-pressed', String(!front));
    onChange();
    if (front) poll();
  }
  coolerTab.onclick = () => show(false);
  frontTab.onclick = () => show(true);
  try {
    const state = await invoke('front_status');
    cfg = state.cfg;
    id('metric').replaceChildren(...Object.entries(label).map(([k, v]) => new Option(v, k)));
    controls();
    status(state);
    if (state.focus) show(true);
  } catch (err) { note(err, true); return; }

  id('select').onchange = e => { selected = e.target.selectedIndex; fields(); handles(); };
  id('add').onclick = () => {
    cfg.widgets.push({ x: 370, y: 40, size: 44, metric: 'clock', color: [255,255,255] });
    selected = cfg.widgets.length - 1;
    controls();
    save();
  };
  id('remove').onclick = () => { cfg.widgets.splice(selected, 1); controls(); save(); };
  id('reset').onclick = async () => {
    const defaults = await invoke('front_defaults');
    cfg.widgets = defaults.widgets;
    selected = 0;
    controls();
    save();
  };
  for (const key of ['x', 'y', 'size', 'color', 'metric']) {
    id(key).onchange = ({ target: el }) => {
      const w = cfg.widgets[selected];
      w[key] = key === 'color' ? rgb(el.value) : key === 'metric' ? el.value :
        clamp(Number(el.value), Number(el.min), Number(el.max));
      controls();
      save();
    };
  }
  id('brightness').oninput = e => { id('level').textContent = e.target.value + '%'; };
  id('brightness').onchange = e => { cfg.brightness = Number(e.target.value); save(); };
  id('bg').onchange = e => { cfg.color = rgb(e.target.value); cfg.background = null; controls(); save(); };
  id('image').onclick = async () => frontDrop(await open({ multiple: false,
    filters: [{ name: '背景图片', extensions: ['png', 'jpg', 'jpeg', 'bmp', 'webp'] }] }));
  id('clear').onclick = () => { cfg.background = null; controls(); save(); };
  id('toggle').onclick = () => { cfg.enabled = !cfg.enabled; save(); };
  setInterval(poll, 1000);
}
