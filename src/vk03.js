import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { editReadings, labels as label, groups, hasSensor } from './sources.js';
import { chooseInstalled, iconCanvas } from './installed.js';
import './vk03.css';

const id = key => document.getElementById('front-' + key);
const hex = rgb => '#' + rgb.map(v => v.toString(16).padStart(2, '0')).join('');
const rgb = hex => hex.slice(1).match(/../g).map(v => parseInt(v, 16));
const clamp = (value, min, max) => Math.max(min, Math.min(max, Math.round(value)));
const page = id('page');
const cooler = document.getElementById('cooler-page');
const frontTab = document.getElementById('tab-front');
const coolerTab = document.getElementById('tab-cooler');
let cfg, selected = 0, drag, loading = false, drawing = false, serial = 0;
let saving = Promise.resolve();
let square = false, width = 960, height = 360, switching = false;
let expanded = false, slotIndex = 0, viewId = 0;
const interactive = ['shortcut','wheel','music','volume','brightness','system_keys'];
const perPanel = [false,true].map(() => ({history:[],future:[], selected:0, title:''}));
let { history, future } = perPanel[0];
const request = (name,args = {}) => invoke(name,{ ...args, square });
const newSlots = n => Array.from({length:n},(_,i) => ({ name:'应用 ' + (i+1), target:null }));
const isLauncher = metric => ['wheel','shortcut'].includes(metric);
function launcherStyle(metric) {
  const dial = metric === 'wheel';
  return {width:dial?112:124,height:112,size:22,show_text:true,show_label:true,
    style:'text',align:'center',font:'bold',color:[247,251,255],fill:[98,232,189],
    panel:16,alpha:100,glow:false,slots:newSlots(dial?6:1)};
}
const extensions = ['mp4','m4v','mkv','webm','avi','mov','wmv','flv','ts','gif','png','jpg','jpeg','webp','bmp'];
let desktop = false, attached = false, idleDesktop = false, touchMode = 'off', desktopBusy = false, desktopError = '';
const dynamic = () => desktop ? !idleDesktop : (cfg?.enabled && /\.(gif|mp4|m4v|mkv|webm|avi|mov|wmv|flv|ts)$/i.test(cfg.background));
let defaults, library = {}, clipboard, tool = 'media', measured, rate = '';
const widgetKeys = ['metric','style','caption','x','y','width','height','size','color','fill','alpha','panel','limit','font','align','show_label','show_text','glow','unit'];
export const isFrontPage = () => !page.hidden;

function note(text, error = false) {
  id('save').textContent = id('save').title = String(text);
  id('save').classList.toggle('error', error);
}

async function preview() {
  if (!isFrontPage() || switching || document.hidden || drawing) return;
  drawing = true;
  try {
    const seq = serial, view = viewId;
    const wheel = expanded ? selected : null;
    const bytes = await request('front_preview',{wheel});
    if (seq !== serial || view !== viewId || wheel !== (expanded ? selected : null)) return;
    const data = new ImageData(new Uint8ClampedArray(bytes), width, height);
    id('canvas').getContext('2d').putImageData(data, 0, 0);
  } finally { drawing = false; }
}

function frontName(s) {
  frontTab.textContent = s.device_name || '345F:9132';
  frontTab.title = frontTab.textContent + ' · 960×360 · 345F:9132';
  frontTab.classList.toggle('live', s.connected && s.cfg.enabled);
}

export function deviceBadge(name, enabled, connected, error) {
  const text = document.getElementById('dev-text');
  const offline = !connected && Boolean(error);
  const state = offline ? '未连接' : !enabled ? '已暂停' : connected ? '已连接' : '连接中';
  text.textContent = name + ' ' + state;
  text.title = error ? text.textContent + ' · ' + error : text.textContent;
  document.getElementById('dev-led').className = 'dev-led' +
    (offline ? ' off' : enabled && connected ? ' on' : '');
}

let desktopOptions;
const portrait = angle => angle === 90 || angle === 270;
function showDesktopOptions(options) {
  desktopOptions = options;
  const vertical = portrait(options.angle);
  const space = id('space');
  if (space.dataset.vertical !== String(vertical)) {
    space.dataset.vertical = String(vertical);
    space.replaceChildren(...[960,1280,1440,1600,1728,1920].map(long=>{
      const short=long*3/8;
      const size=vertical ? short+'×'+long : long+'×'+short;
      const hint=long===960 ? ' · 原尺寸' : (vertical && long===1440 ? ' · 推荐' : '');
      return new Option(size+hint,String(long));
    }));
  }
  space.value=String(vertical ? options.portrait : options.landscape);
  id('angle').value=String(options.angle);
  id('limit').value=String(options.fps);
  id('landscape').hidden=options.angle===0;
}

function status(s) {
  if (!square) frontName(s);
  const live = s.connected && s.cfg.enabled;
  attached = !square && s.desktop != null;
  desktop = attached && !s.desktop_waiting;
  idleDesktop = desktop && s.desktop_idle;
  touchMode = s.desktop_touch || 'off';
  if (desktop && expanded) setExpanded(false);
  page.classList.toggle('desktop',desktop);
  id('desktop').hidden = square;
  id('desktop').disabled = desktopBusy || (!attached && !live);
  id('desktop').textContent = desktop ? '恢复监控' : attached ? '断开副屏' : '扩展桌面';
  id('desktop').title = attached ? '断开扩展桌面，恢复原有监控布局' : '临时接入 Windows 扩展桌面，首次可安装内置驱动';
  id('desktop').setAttribute('aria-pressed',String(attached));
  id('desktop-waiting').hidden = !attached || desktop;
  id('desktop-panel').hidden = !desktop;
  id('desktop-mode').textContent = s.desktop || '正在连接虚拟显示器…';
  if (!desktopBusy && desktop) showDesktopOptions(s.desktop_options);
  const calibrating = touchMode === 'calibrating';
  for (const k of ['angle','space','limit','landscape']) id(k).disabled = desktopBusy || calibrating || !s.desktop;
  id('desktop-touch').disabled = desktopBusy || !s.desktop || touchMode === 'native';
  id('desktop-touch').textContent = ({calibrating:'取消校准',windows:'关闭桌面触摸',native:'系统原生触摸'})[touchMode] || '校准并开启触摸';
  id('desktop-hint').textContent = calibrating ? '请轻点前屏的蓝色圆心并抬手，完成三个点后再操作窗口。当前第 '+(1+(s.calibration_step||0))+' / 3 点。'
    : touchMode==='windows' ? 'Windows 单指触摸已开启，可点按、拖动或滑动。断开副屏后自动关闭。'
    : touchMode==='native' ? '触摸由 Windows 直接处理，Lite 不重复发送输入。'
    : '用 Win + Shift + ← / → 移动窗口。横竖屏分别记忆分辨率，数值越小，文字越大。';
  const issue = desktopError || s.desktop_error || (desktop && s.touch_error) || '';
  id('desktop-error').hidden = square || !issue;
  id('desktop-error').textContent = issue;
  id('device-name').textContent = s.device_name || (square ? '374A:A005' : '345F:9132');
  deviceBadge(id('device-name').textContent, s.cfg.enabled, s.connected, s.error);
  id('indicator').textContent = s.error ? '显示异常' : live ? '已连接' : s.cfg.enabled ? '连接中' : '已暂停';
  const now = performance.now();
  if (!measured || now - measured.at >= 850) {
    if (measured) rate = ((s.frames - measured.count) * 1000 / (now - measured.at)).toFixed(1);
    measured = { at: now, count: s.frames };
  }
  id('indicator').className = s.error ? 'error' : live ? 'on' : '';
  id('info').textContent = s.error || (desktop ? (s.desktop ? '扩展桌面  ·  ' + (idleDesktop ? '静止省电' : '推屏上限 ' + s.desktop_options.fps + ' FPS') : '正在连接副屏…') :
    s.launch_error || s.touch_error || (live ? '已发送 ' + s.frames + ' 帧' + (dynamic() && rate ? '  ·  ' + rate + ' FPS' : '') : s.cfg.enabled ? '正在连接…' : '已暂停输出，可离线编辑'));
  id('info').title = id('info').textContent;
  id('toggle').textContent = s.cfg.enabled ? '暂停显示' : '启用显示';
  id('toggle').classList.toggle('on', s.cfg.enabled);
  id('toggle').disabled = false;
}

async function poll() {
  if (switching || loading || !cfg) return;
  const seq = serial;
  try {
    const s = await request('front_status');
    if (seq !== serial || loading || switching || !isFrontPage()) return;
    cfg.enabled = s.cfg.enabled;
    if (cfg.brightness !== s.cfg.brightness && document.activeElement !== id('brightness')) {
      cfg.brightness = s.cfg.brightness;
      id('brightness').value = cfg.brightness;
      id('level').textContent = cfg.brightness+'%';
    }
    id('touch-state').textContent = s.launch_error || s.touch_error || (s.cfg.touch ? '在实物屏上点按或长按对应控件。仅背景模式停用触控。' : '默认关闭。手动启用后，在实物屏上点按控件才会执行对应操作。');
    status(s);
    if (!dynamic() || !document.hasFocus()) await preview();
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
      await invoke('front_apply', { cfg: copy, square:copy.square });
      if (seq === serial) note('已保存');
    } catch (err) {
      if (seq === serial) {
        note(err, true);
        cfg = (await request('front_status')).cfg;
        controls();
      }
    } finally {
      if (seq === serial) { loading = false; await poll(); }
    }
  }).catch(err => note(err, true));
}


function record() {
  history.push(structuredClone(cfg));
  if (history.length > 60) history.shift();
  future.length = 0;
}
function edit(fn) {
  record();
  fn();
  controls();
  save();
}
function restore(next) {
  cfg = { ...structuredClone(next), square, sleep_off: cfg.sleep_off, enabled: cfg.enabled, touch: cfg.touch, reconnect: cfg.reconnect };
  selected = 0;
}
function undo(from, to) {
  if (!from.length) return;
  to.push(structuredClone(cfg));
  restore(from.pop());
  controls();
  save();
}

function tools(name) {
  tool = name;
  if (name !== 'layers') setExpanded(false);
  updateSlots();
  for (const b of page.querySelectorAll('[data-tool]')) {
    b.setAttribute('aria-pressed', String(b.dataset.tool === name));
    id(b.dataset.tool).hidden = b.dataset.tool !== name;
  }
  id('handles').classList.toggle('editing', name === 'layers');
  if (name === 'themes' && !id('gallery').childElementCount) renderGallery();
}

let themeCards = [];
let themeRequest = 0;
const themeTab = page.querySelector('[data-tool="themes"]');
function activeTheme() {
  return themeCards.find(card => cfg.theme === card.id);
}

const stockMedia = () => cfg.background?.startsWith('builtin://');

function syncTheme() {
  const current = activeTheme();
  const custom = !!current && !stockMedia();
  id('frame').hidden = !custom;
  id('media-help').hidden = custom;
  id('frame-name').textContent = current?.name || '';
  id('frame-opacity').value = cfg.frame_opacity ?? 100;
  id('frame-opacity').disabled = !!cfg.background_only;
  id('motion').disabled = custom;
  if (!custom && current?.animated) id('motion').checked = cfg.background.endsWith('.gif');
  for (const b of id('gallery').children) {
    b.setAttribute('aria-pressed',String(b.dataset.id === current?.id));
  }
  if (current && !custom) id('name').textContent = '内置主题 · '+current.name;
}

async function loadGallery() {
  const view = viewId;
  themeCards = [];
  themeTab.hidden = true;
  id('gallery').replaceChildren();
  id('motion').checked = true;
  const list = await request('builtin_themes');
  if (view !== viewId) return;
  themeCards = list;
  themeTab.hidden = !themeCards.length;
  id('theme-count').textContent = themeCards.length+' 款主题';
  syncTheme();
}

function renderGallery() {
  const view = viewId;
  for (const card of themeCards) {
    const b = document.createElement('button'), image = new Image(), title = document.createElement('span');
    image.alt = '';
    image.loading = 'lazy';
    b.dataset.id = card.id;
    title.textContent = b.title = card.name;
    b.setAttribute('aria-label',card.name);
    b.append(image,title);
    if (card.animated) {
      const tag = document.createElement('small');
      tag.textContent = '动态';
      b.append(tag);
    }
    id('gallery').append(b);
    request('builtin_thumbnail',{id:card.id}).then(bytes => {
      if (view !== viewId || !bytes.byteLength) return;
      const reader = new FileReader();
      reader.onload = () => { image.src = reader.result; };
      reader.readAsDataURL(new Blob([bytes],{type:'image/jpeg'}));
    }).catch(err => { if(view===viewId) note(err,true); });
    b.onclick = async () => {
      if (switching || desktop) return;
      const ticket = ++themeRequest;
      const seq = serial;
      try {
        const next = await request('builtin_scene',{id:card.id,animated:id('motion').checked});
        if (ticket!==themeRequest || view!==viewId || seq!==serial || switching || desktop || next.square!==square) return;
        edit(() => restore({...next,brightness:cfg.brightness}));
      } catch(err) { if (ticket===themeRequest && view===viewId) note(err,true); }
    };
  }
  syncTheme();
  id('gallery').querySelector('[aria-pressed=true]')?.scrollIntoView({block:'nearest'});
}

id('motion').onchange = () => {
  const current = activeTheme();
  if (current?.animated && stockMedia()) edit(() => {
    cfg.background = 'builtin://'+current.id+(id('motion').checked?'.gif':'.png');
  });
};

function snap(pos, axis, size, alt) {
  const max = axis === 'x' ? width : height;
  const guide = id('guide-' + axis);
  guide.hidden = true;
  if (!id('snap').checked || alt) return clamp(pos, 0, max-size);
  const anchors = [0, max/2, max];
  cfg.widgets.forEach((w,i) => {
    if (selected === i) return;
    const span = axis === 'x' ? w.width : w.height;
    anchors.push(w[axis], w[axis] + span/2, w[axis] + span);
  });
  let closest = 5, point;
  for (const a of anchors) for (const d of [0,size/2,size]) {
    const diff = a - d - pos;
    if (Math.abs(diff) < Math.abs(closest)) { closest = diff; point = a; }
  }
  if (point !== undefined) {
    guide.style[axis === 'x' ? 'left' : 'top'] = point * 100 / max + '%';
    guide.hidden = false;
    pos += closest;
  }
  return clamp(pos, 0, max-size);
}

function position(handle, w) {
  Object.assign(handle.style, {left: w.x*100/width+'%', top: w.y*100/height+'%',
    width: w.width*100/width+'%', height: w.height*100/height+'%'});
}
function handles() {
  const box = id('handles');
  box.replaceChildren();
  if (cfg.background_only) return;
  cfg.widgets.forEach((w, index) => {
    const handle = document.createElement('button');
    const corner = document.createElement('i');
    handle.append(corner);
    position(handle, w);
    handle.title = w.caption || (w.metric === 'shortcut' && w.slots[0]?.name) || label[w.metric];
    handle.classList.toggle('selected', index === selected);
    handle.onpointerdown = e => {
      if (e.button !== 0 || drag) return;
      handle.setPointerCapture(e.pointerId);
      drag = { original: {...w}, px:e.clientX, py:e.clientY, resize:e.target === corner };
      slotIndex = 0;
      selected = index;
      box.querySelector('.selected')?.classList.remove('selected');
      handle.classList.add('selected');
      tools('layers');
      fields();
    };
    handle.onpointermove = e => {
      if (!drag || !handle.hasPointerCapture(e.pointerId)) return;
      const rect = box.getBoundingClientRect();
      const dx = (e.clientX-drag.px)*width/rect.width, dy = (e.clientY-drag.py)*height/rect.height;
      const p = drag.original;
      if (drag.resize) {
        w.width = clamp(p.width+dx,w.metric==='system_keys'?200:32,width-p.x);
        w.height = clamp(p.height+dy,w.metric==='system_keys'?36:20,height-p.y);
      } else {
        w.x = snap(p.x+dx,'x',w.width,e.altKey);
        w.y = snap(p.y+dy,'y',w.height,e.altKey);
      }
      position(handle,w);
      for (const k of ['x','y','width','height']) id(k).value = w[k];
    };
    handle.onlostpointercapture = () => {
      if (!drag) return;
      const prev = drag.original;
      drag = null;
      id('guide-x').hidden = id('guide-y').hidden = true;
      if (['x','y','width','height'].some(k => w[k] !== prev[k])) {
        const next = {...w};
        Object.assign(w,prev);
        edit(() => Object.assign(w,next));
      }
    };
    box.append(handle);
  });
}

function fields() {
  const w = cfg.widgets[selected];
  updateSlots();
  id('widget').hidden = !w;
  id('select').disabled = !w;
  id('select').selectedIndex = selected;
  id('remove').disabled = !w;
  id('up').disabled = !w || selected === cfg.widgets.length - 1;
  id('down').disabled = !w || selected === 0;
  id('copy').disabled = !w || cfg.widgets.length >= 80;
  id('paste').disabled = !clipboard;
  const group = w && groups[w.metric];
  const system = w?.metric === 'system_keys';
  id('system-help').hidden = !system;
  id('width').min = system ? 200 : 32;
  id('height').min = system ? 36 : 20;
  id('sources').hidden = !w || (!group && !hasSensor(w.metric));
  id('arc').hidden = !w || w.style !== 'arc' || !!group;
  if (!id('arc').hidden) {
    const arc = w.arc || [-135,270,12];
    ['start','sweep','width'].forEach((part,i)=>{id('arc-'+part).value=arc[i];});
  }
  if (!w) return;
  id('sources').textContent = group ? (group.some(hasSensor) ? '子项与数据源' : '设置子项') : '选择数据源';
  id('sources').title = group ? w.parts.map(k => label[k]).join(' · ') : (w.sources?.[w.metric] ? '已手动指定' : '自动选择');
  const app = isLauncher(w.metric);
  id('fill-name').textContent = group ? '标题色' : app ? '强调色' : '图形';
  id('label-name').textContent = app ? '名称' : '标题';
  id('content-name').textContent = app || system ? '显示控件' : '数值';
  const frequency = ['cpu_freq','gpu_freq','cpu_group','gpu_group'].includes(w.metric);
  const numeric = /^(cpu|gpu|ram)_(temp|usage|power|freq|fan)$/.test(w.metric);
  id('font').querySelector('option[data-dial]')?.remove();
  if (/^dial\d+$/.test(w.font)) {
    const specialFont = new Option('主题数字',w.font);
    specialFont.dataset.dial = '';
    id('font').add(specialFont);
  }
  const network = ['upload','download','network_group'].includes(w.metric);
  const units = frequency ? ['MHz','GHz'] : ['KB/s','MB/s','GB/s','Kbps','Mbps','Gbps'];
  id('unit').replaceChildren(new Option('自动','auto'), ...(frequency || network ? units : []).map(u => new Option(u,u)));
  if (numeric) id('unit').add(new Option(frequency?'仅数字 (MHz)':'仅数字','digits'));
  if (w.metric==='vram_used') id('unit').add(new Option('占用率','percent'));
  const capacity = w.metric==='vram_used' || w.metric==='ram_used';
  const calendar = w.metric==='calendar';
  if (capacity) id('unit').add(new Option('已用/总量','capacity'));
  if (calendar) {
    id('unit').add(new Option('年/月/日','slash'));
    id('unit').add(new Option('含英文星期','slash_day'));
    id('unit').add(new Option('年月日','chinese'));
  }
  id('unit').setAttribute('aria-label',frequency ? '频率单位' : network ? '网速单位' : '数值单位');
  for (const key of widgetKeys) {
    const field = id(key);
    if (field.type === 'checkbox') field.checked = w[key];
    else field.value = field.type === 'color' ? hex(w[key]) : w[key];
  }
  id('unit').hidden = !frequency && !network && !numeric && !capacity && !calendar;
  const special = interactive.includes(w.metric);
  const keys = ['music','volume'].includes(w.metric);
  id('style').disabled = (special && !keys) || !!group;
  for (const option of id('style').options) {
    option.hidden = keys || system ? !['text','keys'].includes(option.value) : option.value === 'keys';
  }
  id('style').options[0].textContent = app ? '上图下字' : '文字';
  id('align').disabled = app || system;
  id('show_label').disabled = system;
  if (system) id('style').value = 'keys';
  if (app) { id('align').value='center'; id('style').value='text'; }
  id('caption').disabled = special && w.metric !== 'wheel';
  id('cap').hidden = special || w.metric === 'progress' || w.style === 'text';
  id('cap').title = '占用率用百分比，网速用 MB/s，频率用 MHz，其他指标用显示单位';
  id('caption').placeholder = w.metric === 'text' ? '输入自定义文字' :
    ['cpu_group','gpu_group'].includes(w.metric) ? '自动显示硬件型号' :
    ['upload','download','network_group'].includes(w.metric) ? '自动显示网卡名称' :
    w.metric === 'shortcut' ? '使用应用名称' : w.metric === 'wheel' ? '快捷轮盘' : '自定义标题';
}

function controls() {
  selected = clamp(selected,0,Math.max(0,cfg.widgets.length-1));
  id('select').replaceChildren(...cfg.widgets.map((w, i) => new Option((i+1)+' · '+(w.caption ||
    (w.metric === 'shortcut' && w.slots[0]?.name) || label[w.metric]), i)));
  id('add').disabled = cfg.widgets.length >= 80;
  id('undo').disabled = !history.length;
  id('redo').disabled = !future.length;
  id('bg').value = hex(cfg.color);
  id('only').checked = cfg.background_only;
  id('touch').checked = cfg.touch;
  id('sleep').checked = cfg.sleep_off;
  id('reconnect').checked = cfg.reconnect;
  id('clear').disabled = !cfg.background;
  for (const k of ['brightness','opacity','fps']) id(k).value = cfg[k];
  for (const k of ['fit','pan_x','pan_y','zoom']) id(k).value = cfg.view[k];
  id('px').textContent = cfg.view.pan_x;
  id('py').textContent = cfg.view.pan_y;
  id('level').textContent = cfg.brightness + '%';
  id('name').textContent = cfg.background?.split(/[/\\]/).pop() || '纯色背景';
  id('name').title = cfg.background || '';
  syncTheme();
  fields();
  handles();
}

export function frontDrop(path) {
  if (desktop || switching || !cfg || !path) return;
  if (!extensions.includes(path.split('.').pop().toLowerCase())) return note('请选择本地视频、GIF 或图片', true);
  tools('media');
  edit(() => {cfg.background = path;});
}
function fit(w) {
  w.width = clamp(w.width,w.metric==='system_keys'?200:32,width);
  w.height = clamp(w.height,w.metric==='system_keys'?36:20,height);
  w.x = clamp(w.x, 0, width-w.width);
  w.y = clamp(w.y, 0, height-w.height);
  return w;
}
function widget(metric,x,y,extras = {}) {
  return fit({...structuredClone(defaults.widgets[0]),metric,x,y,slots:[],sources:{},columns:0,parts:[],style:'text',align:'left',size:42,width:244,height:80,...extras});
}
function groupStyle(metric) {
  const color = {
    cpu_group:[95,226,255], gpu_group:[121,245,197], ram_group:[198,178,255],
    network_group:[255,200,127], date_group:[145,199,255], player_group:[255,169,204]
  };
  const parts = groups[metric].slice(0,({
    cpu_group:4, gpu_group:4, ram_group:3, network_group:2, date_group:3, player_group:4
  })[metric]);
  const single = ['date_group','player_group'].includes(metric);
  return {parts,columns:single?1:0,caption:'',style:'text',show_label:true,show_text:true,
    size:32,width:410,height:single?196:parts.length>2?172:112,align:'center',font:'bold',
    fill:color[metric],color:[245,249,255],glow:false,panel:76,alpha:100};
}

function cards() {
  const card = (key,x,y,width,height,extra) => {
    const metric = key+'_group';
    return widget(metric,x,y,{...groupStyle(metric),width,height,...extra});
  };
  if (square) return [
    card('cpu',12,12,456,133,{columns:4,size:30}),
    card('gpu',12,155,456,133,{columns:4,size:30}),
    card('ram',12,298,202,105,{parts:['ram_usage','ram_used'],columns:2,size:26}),
    card('network',224,298,244,105,{columns:2,size:26}),
    card('date',12,413,456,55,{columns:3,show_label:false,size:29})
  ];
  return [
    card('cpu',16,16,458,192,{columns:2,size:39}),
    card('gpu',486,16,458,192,{columns:2,size:39}),
    card('ram',16,220,306,124,{columns:3,size:29}),
    card('network',334,220,306,124,{columns:2,size:29}),
    card('date',652,220,292,124,{show_label:false,size:30})
  ];
}
function template(name) {
  if (name === 'cards') return cards();
  const accents = defaults.widgets.slice(0,3).map(w => w.fill);
  const time = widget('clock',676,22,{size:58});
  if (name === 'empty') return [];
  if (name === 'nowplaying') {
    const line = (metric,y,size,h,extras) => widget(metric,square?28:37,y,{
      width:square?424:574, height:h, size, color:[238,245,255], align:square?'center':'left', ...extras
    });
    const lines = [
      line('track',square?53:31,square?49:52,86,{font:'bold',color:accents[0]}),
      line('artist',square?163:132,34,60),
      line('album',square?244:201,29,56,{color:[186,207,226]}),
      line('progress',square?340:268,28,66,{font:'mono',style:'bar',align:'center'})
    ];
    if (!square) lines.push(time,widget('music',638,146,{width:300,height:70,size:22}),
      widget('volume',638,229,{width:300,height:70,size:22}));
    else lines.push(widget('clock_short',160,414,{width:160,height:54,size:38,align:'center',font:'mono'}));
    return lines;
  }
  if (square) {
    const row = (metric,y,extras) => widget(metric,30,y,{width:420,height:94,size:48,align:'center',...extras});
    const clock = row('clock',36,{font:'mono',size:83});
    if (name === 'compact') return [clock,row('cpu_usage',181,{style:'bar'}),row('ram_usage',320,{style:'bar',fill:accents[2]})];
    if (name === 'network') return [clock,row('calendar',139,{size:38,height:60}),
      row('upload',219,{style:'bar',size:36,fill:[255,174,105]}),row('download',334,{style:'bar',size:36,fill:accents[1]})];
    if (name === 'rings') return ['cpu_usage','gpu_usage','ram_usage'].map((metric,i) =>
      widget(metric,[20,250,135][i],i===2?247:22,{width:210,height:210,style:i===2?'ball':'gauge',align:'center',fill:accents[i]}));
    return structuredClone(defaults.widgets);
  }
  if (name === 'launchers') return [
    widget('wheel',424,124,launcherStyle('wheel')),
    widget('shortcut',28,124,launcherStyle('shortcut')),
    widget('shortcut',168,124,{...launcherStyle('shortcut'),slots:[{name:'应用 2',target:null}]}),
    time,widget('calendar',676,125,{size:37}),widget('weekday',676,224,{size:40})];
  if (name === 'controls') return [time,widget('music',32,38,{width:535,height:74,size:30}),
    widget('volume',32,146,{width:535,height:74,size:30}),
    widget('brightness',32,238,{width:535,height:80,style:'bar'}),
    widget('calendar',676,132,{size:37}),widget('weekday',676,218,{size:42})];
  if (name === 'rings') return ['cpu_usage','gpu_usage','ram_usage'].map((metric,i) =>
    widget(metric, 36+i*310, 46, {width:266,height:266,size:70,style:i===2?'ball':'gauge',align:'center',
      fill:accents[i],color:[239,248,255]}));
  if (name === 'compact') return [time,widget('cpu_usage',34,36,{style:'bar',height:96}),
    widget('ram_usage',34,164,{style:'bar',height:96,fill:accents[2]})];
  if (name === 'network') return [widget('clock',50,84,{size:108,width:465,height:126,font:'mono'}),
    widget('calendar',54,218,{size:45,width:270}),widget('weekday',330,218,{size:45,width:160}),
    widget('upload',530,56,{width:388,height:104,style:'bar',fill:[255,174,105]}),
    widget('download',530,191,{width:388,height:104,style:'bar',fill:[88,221,247]})];
  return structuredClone(defaults.widgets);
}

function useTemplate(name) {
  edit(() => {
    cfg.widgets = template(name);
    cfg.theme = null;
    cfg.frame_opacity = 100;
    selected = 0;
    cfg.background_only = false;
  });
}

function handleAction(key, action) {
  id(key).onclick = async () => {
    try { await action(); } catch (err) { note(err,true); }
  };
}
async function refreshLibrary(name = null, scene = null) {
  const view = viewId;
  const items = await request('front_library',{name,cfg:scene});
  if (view !== viewId) return;
  library = items;
  const names = Object.keys(library);
  id('list').replaceChildren(...names.map(n => new Option(n,n)));
  if (scene) id('list').value = name;
  id('list').disabled = id('load').disabled = id('delete').disabled = !names.length;
}

function initLibrary() {
  for (const b of page.querySelectorAll('[data-layout]')) b.onclick = () => useTemplate(b.dataset.layout);
  id('list').onchange = () => { id('title').value = id('list').value; };
  handleAction('store', async () => {
    const name = id('title').value.trim();
    if (!name) return id('title').focus();
    if (Object.hasOwn(library,name) && !confirm('覆盖方案「'+name+'」？')) return;
    await refreshLibrary(name,cfg);
    note('方案已保存');
  });
  handleAction('load', () => {
    const name = id('list').value;
    if (library[name]?.square !== square) return;
    edit(() => restore(library[name]));
    id('title').value = name;
  });
  handleAction('delete', async () => {
    const name = id('list').value;
    if (confirm('从方案库删除「'+name+'」？当前画面和素材会保留。')) {
      await refreshLibrary(name);
      id('title').value = '';
      note('方案已删除');
    }
  });
  handleAction('import', async () => {
    const view = viewId;
    const scene = await request('front_bundle',{cfg:null});
    if (!scene || viewId !== view || square !== scene.square) return;
    let n = 1;
    while (Object.hasOwn(library,'导入方案 '+n)) n++;
    const name = '导入方案 '+n;
    await refreshLibrary(name,scene);
    id('title').value = name;
    note('已导入，点击载入预览');
  });
  handleAction('export',async () => {
    if (await request('front_bundle',{cfg})) note('已导出方案与素材');
  });
}

function initLayers() {
  const current = () => cfg.widgets[selected];
  id('sources').onclick = () => {
    const w = current();
    editReadings(w, changes => {
      if (current() === w) edit(() => Object.assign(w,changes));
    });
  };
  id('select').onchange = e => { setExpanded(false); slotIndex = 0; selected = e.target.selectedIndex; fields(); handles(); };
  function add(w) {
    edit(() => {
      cfg.background_only = false;
      cfg.widgets.push(fit(w));
      selected = cfg.widgets.length-1;
    });
  }
  id('add').onclick = () => add(widget('text',width/2-122,height/2-40,{caption:'自定义文字',color:[255,255,255]}));
  id('copy').onclick = () => add({...structuredClone(current()),x:current().x+16,y:current().y+16});
  id('remove').onclick = () => edit(() => cfg.widgets.splice(selected,1));
  id('reset').onclick = () => useTemplate('default');
  id('alignbox').onclick = () => edit(() => {
    const w = current();
    w.x = Math.round((width-w.width)/2);
    w.y = Math.round((height-w.height)/2);
  });
  for (const [key,d] of [['up',1],['down',-1]]) id(key).onclick = () => edit(() => {
    const w = cfg.widgets.splice(selected,1)[0];
    selected += d;
    cfg.widgets.splice(selected,0,w);
  });
  id('pick').onclick = () => {
    const {metric,caption,x,y,unit,limit,slots,parts,columns,sources,...style} = current();
    clipboard = structuredClone(style);
    fields();
    note('已复制样式');
  };
  id('paste').onclick = () => edit(() => {
    const item = fit(Object.assign(current(),structuredClone(clipboard)));
    if (groups[item.metric]) item.style = 'text';
  });
  ['start','sweep','width'].forEach((part,i)=>{
    id('arc-'+part).onchange=({target})=>edit(()=>{
      const w=current();
      w.arc ||= [-135,270,12];
      const next=clamp(Math.round(+target.value),+target.min,+target.max);
      if (i!==1 || next!==0) w.arc[i]=next;
    });
  });
  for (const key of widgetKeys) {
    id(key).onchange = ({target:el}) => edit(() => {
      const w = current();
      w[key] = el.type === 'checkbox' ? el.checked : el.type === 'color' ? rgb(el.value) :
        el.type === 'number' ? clamp(+el.value,+el.min,+el.max) : el.value;
      if (key === 'metric') {
        slotIndex = 0;
        Object.assign(w,{slots:[],sources:{},parts:[],columns:0,unit:'auto'});
        if (w.style==='keys') w.style='text';
        if (groups[w.metric]) Object.assign(w,groupStyle(w.metric));
        if (w.caption === '自定义文字' || interactive.includes(w.metric)) w.caption = '';
        if (isLauncher(w.metric)) Object.assign(w,launcherStyle(w.metric));
        if (w.metric === 'system_keys') Object.assign(w,{
          width:280,height:46,size:24,style:'keys',align:'center',show_text:true,
          show_label:false,fill:[121,97,220],color:[255,255,255],alpha:100,panel:88,
        });
        if (w.metric === 'progress') Object.assign(w,{style:'bar',align:'center',size:26,width:282,height:70});
        if (w.metric === 'text') w.caption ||= '自定义文字';
        if (['music','volume','brightness'].includes(w.metric)) {
          Object.assign(w, {width:420,height:76,size:26,show_text:true,style:w.metric==='brightness'?'bar':'text'});
        }
        if (['clock','calendar','date','weekday','clock_short','text','track','artist','album'].includes(w.metric)) w.style = 'text';
        w.limit = ({cpu_power:200,gpu_power:400,cpu_freq:6000,gpu_freq:3000,cpu_fan:3000,gpu_fan:3000,clock:60,clock_short:60})[w.metric] || 100;
      }
      if (key === 'style') {
        if (['arc','ball','gauge','needle','segments','pointer'].includes(w.style)) {
          w.width = w.height = 200;
          w.size = Math.min(48,w.size);
        }
        w.align = w.style === 'text' ? 'left' : 'center';
      }
      fit(w);
    });
  }
  window.addEventListener('keydown',e => {
    if (desktop) return;
    if (!isFrontPage() || switching || drag || document.querySelector('dialog[open]') || e.target.matches('input,select,textarea') || e.isComposing) return;
    const key = e.key.toLowerCase();
    if (e.ctrlKey && key === 'z') (e.shiftKey ? id('redo') : id('undo')).click();
    else if (e.ctrlKey && key === 'y') id('redo').click();
    else if (tool !== 'layers' || !current() || cfg.background_only) return;
    else if (e.ctrlKey && key === 'd') id('copy').click();
    else if (key === 'delete') id('remove').click();
    else if (key.startsWith('arrow')) {
      const step = e.shiftKey ? 10 : 1;
      edit(() => {
        const w = current();
        w.x += ((key === 'arrowright')-(key === 'arrowleft'))*step;
        w.y += ((key === 'arrowdown')-(key === 'arrowup'))*step;
        fit(w);
      });
    } else return;
    e.preventDefault();
  });
}

function setExpanded(value) {
  if (expanded === value) return;
  expanded = value;
  id('expand').textContent = value ? '收起轮盘' : '预览轮盘';
  id('expand').setAttribute('aria-pressed', String(value));
  page.classList.toggle('expanded',value);
  if (!switching) preview().catch(err => note(err,true));
}

function slotButton(slot,i) {
  const button = document.createElement('button');
  button.type = 'button';
  button.setAttribute('aria-pressed',String(slotIndex === i));
  button.title = (i+1) + ' · ' + slot.name + (slot.target ? '' : ' · 未绑定');
  button.setAttribute('aria-label',button.title);
  const marker = document.createElement('span');
  marker.className = 'slot-mark';
  marker.setAttribute('aria-hidden','true');
  marker.textContent = slot.target ? '▦' : '+';
  const name = document.createElement('span');
  name.className='slot-title';
  name.textContent = slot.name;
  button.append(marker,name);
  button.onclick = () => {
    slotIndex=i;
    updateSlots();
    id('slot').children[i]?.focus({preventScroll:true});
  };
  // edit() queues the new canvas immediately after controls(). Wait for that
  // commit before requesting the pixels for a newly bound application.
  if (slot.target) queueMicrotask(async () => {
    try {
      await saving;
      if (!button.isConnected) return;
      const bytes = await invoke('front_icon',{target:slot.target});
      if (!button.isConnected || bytes?.byteLength !== 64*64*4) return;
      marker.replaceWith(iconCanvas(bytes));
    } catch { /* The placeholder remains available for rebinding. */ }
  });
  return button;
}

function updateSlots() {
  const w = cfg?.widgets[selected];
  const wheel = w?.metric === 'wheel';
  const binding = !square && tool === 'layers' && (wheel || w?.metric === 'shortcut');
  id('bindings').hidden = !binding;
  page.classList.toggle('binding',binding);
  if (!binding || !wheel || cfg.background_only) setExpanded(false);
  if (!binding) return;
  id('order').hidden = !wheel;
  id('bindings').classList.toggle('single',!wheel);
  const slots = w.slots;
  slotIndex = clamp(slotIndex,0,slots.length-1);
  const slot = slots[slotIndex];
  id('slot').replaceChildren(...slots.map(slotButton));
  id('more').disabled = slots.length >= 8;
  id('less').disabled = slots.length <= 1;
  id('earlier').disabled = slotIndex === 0;
  id('later').disabled = slotIndex >= slots.length-1;
  id('alias').disabled = !slot;
  id('alias').value = slot?.name || '';
  id('unbind').disabled = !slot?.target;
  id('target').title = slot?.target || '';
  id('target').textContent = slot?.target?.startsWith('app:') ? '已安装应用 · ' + slot.name :
    slot?.target?.split(/[/\\]/).pop() || '未绑定';
  id('expand').disabled = cfg.background_only || !w.show_text || !w.alpha;
  if (id('expand').disabled) setExpanded(false);
  const hint = wheel ? '按顺时针排列，最多 8 项。长按轮盘滑向应用，松开启动，滑回中心取消。' : '点按实物屏上的图标即可启动应用。';
  id('gesture').textContent = hint + (cfg.touch ? '' : ' 在「设备」启用触控后生效。') + ' 预览不会启动程序。';
}

function initSlots() {
  const current = () => cfg.widgets[selected].slots;
  id('expand').onclick = () => setExpanded(!expanded);
  id('more').onclick = () => edit(() => {
    slotIndex = current().length;
    current().push({name:'应用 '+(slotIndex+1),target:null});
  });
  id('less').onclick = () => edit(() => current().splice(slotIndex,1));
  for (const [key,delta] of [['earlier',-1],['later',1]]) {
    id(key).onclick = () => edit(() => {
      const [slot] = current().splice(slotIndex,1);
      slotIndex += delta;
      current().splice(slotIndex,0,slot);
    });
  }
  id('alias').onchange = e => edit(() => {
    const name = e.target.value.trim() || '应用 '+(slotIndex+1);
    if (!current().length) current().push({name,target:null});
    else current()[slotIndex].name = name;
  });
  id('unbind').onclick = () => edit(() => { current()[slotIndex].target = null; });
  async function bind(installed) {
    const slots = current(), i = slotIndex, view = viewId;
    const app = installed ? await chooseInstalled(slots[i]?.target) : await invoke('choose_application');
    if (!app || view !== viewId || cfg.widgets[selected]?.slots !== slots || slotIndex !== i) return;
    edit(() => { slots[i] = app; });
  }
  handleAction('installed',()=>bind(true));
  handleAction('bind',()=>bind(false));
}

function configureCanvas() {
  width = square ? 480 : 960;
  height = square ? 480 : 360;
  page.classList.toggle('square',square);
  id('dimensions').textContent = width + ' × ' + height;
  id('canvas').width = width;
  id('canvas').height = height;
  id('canvas').setAttribute('aria-label', id('dimensions').textContent + ' 实时预览');
  id('width').max = width;
  id('height').max = height;
  id('x').max = width-32;
  id('y').max = height-20;
  id('classic').hidden = !square;
  for (const el of page.querySelectorAll('[data-touch]')) el.hidden = square;
  id('usb').textContent = square ? '374A:A005' : '345F:9132 · MI_03';
  id('resolution').textContent = square ? '480 × 480' : '横向 960 × 360　物理 360 × 960';
  id('sleep-hint').textContent = square ? '睡眠前发送黑帧，背光可能仍亮。唤醒时恢复之前的输出。' : '睡眠前关闭显示，唤醒后重新连接。已暂停的屏幕保持暂停。';
  id('metric').replaceChildren(...Object.entries(label).filter(([k]) => !square || !interactive.includes(k)).map(([k, v]) => new Option(v, k)));
  measured = null;
  rate = '';
  clipboard = null;
  slotIndex = 0;
  const panel = perPanel[Number(square)];
  ({history,future,selected} = panel);
  id('title').value = panel.title;
  library = {};
  id('list').replaceChildren();
  id('list').disabled = id('load').disabled = id('delete').disabled = true;
  tools('media');
  controls();
  note('');
}

async function prepareDriver() {
  const [status,license] = await invoke('desktop_driver',{install:false});
  if (status === 'ready') return true;
  if (status === 'conflict') throw new Error('发现其他版本或已有的 MttVDD 配置，未覆盖。请先检查驱动与分辨率设置。');
  const modal = id('driver'), install = id('driver-install'), cancel = id('driver-cancel');
  const upgrade = status==='upgrade';
  id('driver-note').textContent = upgrade
    ? '检测到 Lite 的旧版分辨率配置。将备份原文件并更新为横竖各六档，使用 MttVDD 的程序共享此配置。无需重装驱动。'
    : status==='configure'
    ? '驱动已安装。将为副屏添加横竖各六档分辨率。'
    : '首次使用需要安装内置的 MttVDD 26.12.3 x64 签名驱动，并创建副屏分辨率配置。无需联网。';
  id('driver-license').textContent = 'https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/tag/26.12.3\n\n'+license;
  id('driver-state').textContent = '';
  install.textContent = upgrade?'更新分辨率并连接':status==='configure'?'配置并连接':'安装并连接';
  install.disabled = cancel.disabled = false;
  return new Promise(resolve=>{
    modal.oncancel = e=>{if(install.disabled)e.preventDefault();};
    modal.onclose=()=>resolve(modal.returnValue==='ready');
    cancel.onclick=()=>modal.close('cancel');
    install.onclick=async()=>{
      install.disabled = cancel.disabled = true;
      id('driver-state').textContent = upgrade?'正在备份并更新分辨率配置…':'正在准备驱动。如 Windows 提示，请核对发布者 SignPath Foundation。';
      try {
        const [result] = await invoke('desktop_driver',{install:true});
        if (result!=='ready') throw new Error('Windows 未确认副屏驱动，请检查系统提示。');
        modal.close('ready');
      } catch(err) {
        install.disabled = cancel.disabled = false;
        id('driver-state').textContent = String(err);
      }
    };
    modal.returnValue='cancel';
    modal.showModal();
  });
}

export async function initFront(studio,finishClassic,onChange) {
  async function show(wantSquare, mode = studio) {
    if (switching || drag) return;
    switching = true;
    page.inert = cooler.inert = true;
    try {
      await saving;
      if (page.hidden) await finishClassic();
      if (mode !== studio) {
        await invoke('square_mode',{studio:mode});
        studio = mode;
      }
      if (cfg) {
        const old = perPanel[Number(square)];
        old.selected = selected;
        old.title = id('title').value;
      }
      const classic = wantSquare && !studio;
      ++viewId;
      ++serial;
      setExpanded(false);
      if (!classic) {
        const [state, initial] = await Promise.all(['front_status','front_defaults'].map(cmd => invoke(cmd,{square:wantSquare})));
        square = wantSquare;
        cfg = state.cfg;
        defaults = initial;
        configureCanvas();
        loadGallery().catch(err => note(err,true));
        status(state);
        refreshLibrary().catch(err => note(err,true));
      }
      page.hidden = classic;
      document.getElementById('sync-status').hidden = !classic;
      cooler.hidden = !classic;
      frontTab.setAttribute('aria-pressed',String(!wantSquare));
      coolerTab.setAttribute('aria-pressed',String(wantSquare));
      page.scrollTop = 0;
      await onChange();
    } catch (err) {
      if (page.hidden) alert(String(err));
      else note(err,true);
    } finally {
      switching = false;
      page.inert = cooler.inert = false;
      if (!page.hidden) { poll(); preview().catch(err => note(err,true)); }
    }
  }
  coolerTab.onclick = () => show(true);
  frontTab.onclick = () => show(false);
  id('classic').onclick = () => show(true,false);
  document.getElementById('square-studio').onclick = () => show(true,true);
  initSlots();
  for (const b of page.querySelectorAll('[data-tool]')) b.onclick = () => tools(b.dataset.tool);
  initLayers();
  initLibrary();
  id('undo').onclick = () => undo(history,future);
  id('redo').onclick = () => undo(future,history);
  id('brightness').oninput = e => { id('level').textContent = e.target.value + '%'; };
  for (const key of ['brightness','opacity','fps']) id(key).onchange = e => edit(() => {
    const el = e.target;
    cfg[key] = el.type === 'number' ? clamp(+el.value,+el.min,+el.max) : +el.value;
  });
  id('pan_x').oninput = e => { id('px').textContent = e.target.value; };
  id('pan_y').oninput = e => { id('py').textContent = e.target.value; };
  for (const k of ['fit','pan_x','pan_y','zoom']) id(k).onchange = e => edit(() => {
    cfg.view[k] = k === 'fit' ? e.target.value : clamp(+e.target.value,+e.target.min,+e.target.max);
  });
  id('center').onclick = () => edit(() => {cfg.view = structuredClone(defaults.view);});
  id('reconnect').onchange = e => {cfg.reconnect = e.target.checked; save();};
  id('sleep').onchange = e => {cfg.sleep_off = e.target.checked; save();};
  id('touch').onchange = e => {cfg.touch = e.target.checked; save();};
  id('only').onchange = e => edit(() => {cfg.background_only = e.target.checked;});
  id('frame-opacity').onchange = e => edit(() => {cfg.frame_opacity = clamp(+e.target.value,0,100);});
  id('bg').onchange = e => edit(() => {cfg.color = rgb(e.target.value);});
  handleAction('image',async () => {
    const view = viewId;
    const path = await open({multiple:false,filters:[{name:'视频、GIF 与图片',extensions}]});
    if (view === viewId) frontDrop(path);
  });
  id('clear').onclick = () => edit(() => {cfg.background = null;});
  id('toggle').onclick = () => {cfg.enabled = !cfg.enabled;save();};
  async function desktopAction(action) {
    if (desktopBusy || square || switching || drag) return;
    const view = viewId;
    desktopBusy = true;
    desktopError = '';
    for (const k of ['desktop','angle','space','limit','landscape','desktop-touch']) id(k).disabled = true;
    try {
      await saving;
      if (view !== viewId || switching) return;
      ++serial;
      await action();
    } catch (err) {
      desktopError = String(err);
    } finally {
      desktopBusy = false;
      if (view === viewId) await poll();
    }
  }
  id('desktop').onclick = () => desktopAction(async()=>{
    const enabled = !attached;
    if (enabled && !await prepareDriver()) return;
    if (!square && !switching) await invoke('front_desktop',{enabled});
  });
  function setDesktopOptions(change) {
    const options={...desktopOptions,...change};
    return desktopAction(()=>invoke('front_desktop_options',{options}));
  }
  id('angle').onchange=()=>setDesktopOptions({angle:Number(id('angle').value)});
  id('landscape').onclick=()=>setDesktopOptions({angle:0});
  id('limit').onchange=()=>setDesktopOptions({fps:Number(id('limit').value)});
  id('space').onchange=()=>setDesktopOptions({
    [portrait(desktopOptions.angle)?'portrait':'landscape']:Number(id('space').value)
  });
  id('desktop-touch').onclick = () => desktopAction(()=>invoke('front_desktop_touch',{enabled:touchMode==='off'}));
  handleAction('diag',async () => {
    try {id('report').textContent = await invoke('front_inventory');}
    catch (e) {id('report').textContent = String(e);}
  });
  try {
    const front = await invoke('front_status',{square:false});
    frontName(front);
    await show(!front.focus);
  } catch (err) { note(err,true); }
  setInterval(() => {
    if (isFrontPage()) poll();
    if (!isFrontPage() || square) invoke('front_status',{square:false}).then(frontName).catch(() => {});
  },1000);
  setInterval(() => {
    if (dynamic() && document.hasFocus() && !loading && !switching) preview().catch(e => note(e,true));
  },1000/15);
}
