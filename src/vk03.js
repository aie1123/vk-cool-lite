import {desktopControls} from './desktopControls.js';
import {createGallery} from './themeGallery.js';
import {createTemplates, interactive, isLauncher, configureMetric} from './templates.js';
import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { editReadings, labels as label, groups, hasSensor } from './sources.js';
import { chooseInstalled, iconCanvas } from './installed.js';
import { acceptsShortcuts, editHistory, historyShortcut } from './editorInput.js';
import { createCanvas } from './editorCanvas.js';
import { chooseWidget } from './workbench.js';
import { framing } from './framing.js';
import { createProjects } from './projects.js';
import { confirmAction } from './decisions.js';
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
const perPanel = [false,true].map(() => ({
  history:editHistory(60), selected:0, slotIndex:0, title:'', tool:'media',
  snap:id('snap').checked, scroll:new Map(),
}));
const session = () => perPanel[Number(square)];
const request = (name,args = {}) => invoke(name,{ ...args, square });
const extensions = ['mp4','m4v','mkv','webm','avi','mov','wmv','flv','ts','gif','png','jpg','jpeg','webp','bmp'];
let desktop = false, idleDesktop = false;
const dynamic = () => desktop ? !idleDesktop : (cfg?.enabled && (
  /\.(gif|mp4|m4v|mkv|webm|avi|mov|wmv|flv|ts)$/i.test(cfg.background) ||
  (activeTheme()?.widget_motion && cfg.theme_motion !== false && !cfg.background_only)
));
let defaults, fit, widget, template, clipboard, tool = 'media', measured, rate = '';
const widgetKeys = ['metric','style','caption','x','y','width','height','size','color','fill','alpha','panel','limit','font','align','show_label','show_text','glow','unit'];
export const isFrontPage = () => !page.hidden;

function note(text, error = false) {
  id('save').textContent = id('save').title = String(text);
  id('save').classList.toggle('error', error);
}

function capture(pointer) {
  drag = pointer;
  if (!pointer && session().recovered) queueMicrotask(finishRecovery);
}

const crop=framing({
  read:draftView=>request('front_preview',{draftView}),
  view:()=>cfg.view,
  commit:next=>edit(()=>{cfg.view=next;}),
  lock:capture,
  note,
  release:()=>queueMicrotask(()=>{if (!loading) preview().catch(err=>note(err,true));}),
});
async function preview() {
  if (crop.active() || !isFrontPage() || switching || document.hidden || drawing) return;
  drawing = true;
  try {
    const seq = serial, view = viewId;
    const wheel = expanded ? selected : null;
    const bytes = await request('front_preview',{wheel});
    if (crop.active() || seq !== serial || view !== viewId || wheel !== (expanded ? selected : null)) return;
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

const projection = desktopControls({
  viewId:()=>viewId, blocked:()=>square || switching || drag || !isFrontPage(),
  saving:()=>saving, invalidate:()=>{++serial;}, poll,
  toggle:()=>{cfg.enabled=!cfg.enabled;save();},
});

function status(s) {
  if (!square) frontName(s);
  const live = s.connected && s.cfg.enabled;
  const attached = !square && s.desktop != null;
  desktop = attached && !s.desktop_waiting;
  idleDesktop = desktop && s.desktop_idle;
  projection.render(s,square,desktop);
  if (desktop) {
    crop.close();
    drag?.cancel();
  }
  if (desktop && expanded) setExpanded(false);
  page.classList.toggle('desktop',desktop);
  id('device-name').textContent = s.device_name || (square ? '374A:A005' : '345F:9132');
  deviceBadge(id('device-name').textContent, s.cfg.enabled, s.connected, s.error);
  const now = performance.now();
  if (!measured || s.frames < measured.count || now - measured.at >= 850) {
    rate = measured && s.frames >= measured.count
      ? ((s.frames - measured.count) * 1000 / (now - measured.at)).toFixed(1) : '';
    measured = { at: now, count: s.frames };
  }
  const detail = desktop
    ? (idleDesktop?'静止省电':'扩展中')+' · '+(rate || '—')+' FPS · 上限 '+s.desktop_options.fps+' FPS'
    : s.launch_error || s.touch_error || (live
      ? (activeTheme()?.name || '自定义')+(Number(rate)>0 ? ' · '+rate+' FPS' : '')
      : s.cfg.enabled ? '正在连接…' : '已暂停输出，可离线编辑');
  id('info').textContent = s.error || detail;
  id('info').title = id('info').textContent;
  id('toggle').textContent = s.cfg.enabled ? (attached?'断开并暂停':'暂停输出') : '恢复输出';
  id('toggle').classList.toggle('off', !s.cfg.enabled);
  id('revision').textContent = !s.cfg.enabled ? '仅编辑' : s.revision==null ? '' :
    live && s.sent_revision===s.revision ? '已推送' : '等待推送';
  document.getElementById('mode-state').textContent=square?'自由布局 · 无触摸':desktop?'扩展桌面':
    s.cfg.background_only?'仅背景 · 触控暂停':s.cfg.touch?'监控触控已开':'监控触控已关';
  id('toggle').classList.toggle('on', s.cfg.enabled);
  id('toggle').disabled = projection.busy() || loading;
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
  } catch (err) { if (seq === serial && isFrontPage()) note(err, true); }
}

// input can precede change by many seconds while typing, or during IME composition.
// A recovery read may restore the last working layout only before a new draft.
let pendingInput;
page.addEventListener('input', e => { pendingInput = e.target; });
for (const event of ['change','focusout']) page.addEventListener(event, e => {
  if (pendingInput !== e.target) return;
  pendingInput = null;
  finishRecovery();
});

function finishRecovery() {
  const panel = session();
  if (!panel.recovered || drag || pendingInput) return;
  cfg = panel.recovered;
  panel.recovered = null;
  controls();
}

function save() {
  crop.close();
  const seq = ++serial;
  const view = viewId;
  const current = () => seq === serial && view === viewId;
  const copy = structuredClone(cfg);
  loading = true;
  id('toggle').disabled = true;
  note('正在保存…');
  saving = saving.then(async () => {
    if (!current()) return;
    const panel = session();
    const checkpoint = panel.history.checkpoint();
    try {
      await invoke('front_apply', { cfg: copy, square:copy.square });
      panel.accepted = checkpoint;
      panel.recovered = null;
      if (current()) note('已保存');
    } catch (err) {
      if (!current()) return;
      note('未保存 · '+err, true);
      const recovered = await request('front_status');
      if (!current()) return;
      panel.history.rollback(panel.accepted);
      // Defer restoration during a live gesture or IME input. Its next
      // commit must undo to the accepted layout, never to the rejected one.
      panel.recovered = recovered.cfg;
      finishRecovery();
    } finally {
      if (current()) { loading = false; await poll(); }
    }
  }).catch(err => { if (current()) note('未保存 · 回读失败 · '+err, true); });
}


const selection = () => ({selected,slotIndex});
function edit(fn) {
  const entry = {config:session().recovered ?? structuredClone(cfg), target:selection()};
  session().recovered = null;
  fn();
  session().history.record(entry);
  controls();
  // A later click may change selection without changing the scene. Redo must
  // still restore the layer and wheel slot that were edited by this action.
  entry.reverse = selection();
  save();
}
function restore(next, target = {}) {
  cfg = { ...structuredClone(next), square, sleep_off: cfg.sleep_off, enabled: cfg.enabled, touch: cfg.touch, reconnect: cfg.reconnect };
  selected = target.selected ?? 0;
  slotIndex = target.slotIndex ?? 0;
}
function undo(direction) {
  const entry = session().history.step(direction, ({target,reverse}) => ({
    config:structuredClone(cfg),target:reverse,reverse:target,
  }));
  if (!entry) return;
  restore(entry.config,entry.target);
  controls();
  save();
}

function syncCatalog(name) {
  const visible=['library','templates','themes'].includes(name);
  id('catalog').setAttribute('aria-pressed',String(visible));
  document.getElementById('catalog-tabs').hidden=!visible;
}
function rememberScroll() {
  if (!isFrontPage() || desktop) return;
  const gallery = id('gallery');
  session().scroll.set(tool,{
    top:id('scroll').scrollTop, listTop:gallery.scrollTop, listLeft:gallery.scrollLeft,
  });
}
function restoreScroll() {
  const pos = session().scroll.get(tool);
  id('scroll').scrollTop = pos?.top ?? 0;
  if (tool==='themes') {
    if (pos) id('gallery').scrollTo(pos.listLeft,pos.listTop);
    else id('gallery').scrollTop=0;
  }
}
function tools(name) {
  crop.close();
  const changed = name !== tool;
  if (changed && !switching) rememberScroll();
  syncCatalog(name);
  tool = name;
  if (name !== 'layers') setExpanded(false);
  updateSlots();
  for (const b of page.querySelectorAll('[data-tool]')) {
    b.setAttribute('aria-pressed', String(b.dataset.tool === name));
    id(b.dataset.tool).hidden = b.dataset.tool !== name;
  }
  id('handles').classList.toggle('editing', name === 'layers');
  for (const button of id('handles').children) {
    button.setAttribute('aria-pressed',String(name==='layers' && button.classList.contains('selected')));
  }
  if (!switching && name === 'themes' && !id('gallery').childElementCount) renderGallery();
  if (changed && !switching) restoreScroll();
}

const stockMedia=()=>cfg.background?.startsWith('builtin://');
const {activeTheme, syncTheme, loadGallery, renderGallery, themeTab}=createGallery({
  active:()=>cfg, session, request, edit, note, tools, restoreScroll, stockMedia,
  apply:scene=>edit(()=>restore(scene)),
  currentTool:()=>tool, blocked:()=>switching || desktop,
  viewId:()=>viewId, revision:()=>serial,
});

const handles = createCanvas({
  id, isLauncher,
  state: () => ({
    width, height, selected, busy:!!drag || switching || desktop,
    widgets:cfg.background_only ? [] : cfg.widgets,
    active:tool==='layers' && !cfg.background_only ? cfg.widgets[selected] : null,
  }),
  title:w => w.caption || (w.metric==='shortcut' && w.slots[0]?.name) || label[w.metric],
  select(index) {
    if (selected!==index) slotIndex = 0;
    selected = index;
    tools('layers');
    fields();
  },
  capture,
  commit(w,position) { edit(() => Object.assign(w,position)); },
});

function fields() {
  const w = cfg.widgets[selected];
  updateSlots();
  id('widget').hidden = !w;
  id('metric').hidden = id('caption').hidden = !w;
  document.getElementById('layer-count').textContent=cfg.widgets.length;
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
  for (const key of ['panel','alpha']) document.getElementById(key+'-slider').value=w[key] ?? 0;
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
  id('select').replaceChildren(...cfg.widgets.map((w, i) => {
    const title=w.caption || (w.metric==='shortcut' && w.slots[0]?.name) || label[w.metric];
    const main=w.metric.endsWith('_usage') && w.width>100 && w.size>=54;
    return new Option(String(i+1).padStart(2,'0')+'　'+title+(main?' · 主数值':''),i);
  }));
  id('add').disabled = cfg.widgets.length >= 80;
  id('undo').disabled = !session().history.canUndo;
  id('redo').disabled = !session().history.canRedo;
  id('bg').value = hex(cfg.color);
  id('only').checked = cfg.background_only;
  id('touch').checked = cfg.touch;
  id('sleep').checked = cfg.sleep_off;
  id('reconnect').checked = cfg.reconnect;
  id('clear').disabled = id('reframe').disabled = !cfg.background;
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
async function useTemplate(name) {
  const builtin=stockMedia(), view=viewId, seq=serial;
  const title=page.querySelector('[data-layout="'+name+'"]')?.textContent || '综合监控';
  const impact=builtin ? '内置底图带有装饰，默认换成纯色以避免叠图。' : '保留当前背景，移除旧主题组件框。';
  if (!await confirmAction('使用「'+title+'」模板','替换本屏控件与应用绑定。'+impact+
      (cfg.touch?'实物触控将保持开启，请留意新按键位置。':'')+'可撤销。','应用模板',null,builtin)) return;
  if (view!==viewId || seq!==serial || desktop || switching) return;
  edit(() => {
    cfg.widgets = template(name);
    if (builtin && !document.querySelector('#keep-art input').checked) cfg.background=null;
    cfg.theme = null;
    cfg.frame_opacity = 100;
    selected = 0;
    cfg.background_only = false;
  });
  tools('layers');
}

function handleAction(key, action) {
  id(key).onclick = async () => {
    try { await action(); } catch (err) { note(err,true); }
  };
}
const projects = createProjects({
  request, note, active:()=>cfg,
  apply:scene=>edit(()=>restore(scene)),
  showLibrary:()=>tools('library'),
});
function initLibrary() {
  id('catalog').onclick=()=>tools(themeTab.hidden ? 'templates' : 'themes');
  for (const b of page.querySelectorAll('[data-layout]')) b.onclick = () => useTemplate(b.dataset.layout);
}

function initLayers() {
  const current = () => cfg.widgets[selected];
  for (const key of ['panel','alpha']) {
    const slider=document.getElementById(key+'-slider');
    slider.oninput=()=>{id(key).value=slider.value;};
    slider.onchange=()=>edit(()=>{current()[key]=Number(slider.value);});
  }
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
      slotIndex=0;
      cfg.widgets.push(fit(w));
      selected = cfg.widgets.length-1;
    });
  }
  id('add').onclick = () => chooseWidget(id('metric').options,metric=>{
    const w=widget(metric,0,0,{caption:'',color:[255,255,255]});
    configureMetric(w);
    w.x=Math.round((width-w.width)/2);
    w.y=Math.round((height-w.height)/2);
    add(w);
  });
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
      if (key === 'metric') {slotIndex=0;configureMetric(w);}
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
    if (!isFrontPage() || switching || drag || !acceptsShortcuts(e)) return;
    const key = e.key.toLowerCase();
    const action = historyShortcut(e);
    if (action) id(action).click();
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

// Keep buttons in place while an alias input loses focus on pointerdown.
// Otherwise the change event can destroy the very slot being clicked.
const slotTargets = new WeakMap();
function updateSlotButton(slot,i) {
  const row = id('slot');
  const button = row.children[i] || row.appendChild(document.createElement('button'));
  button.type = 'button';
  button.setAttribute('aria-pressed',String(slotIndex === i));
  button.title = (i+1) + ' · ' + slot.name + (slot.target ? '' : ' · 未绑定');
  button.setAttribute('aria-label',button.title);
  button.onclick = () => {
    slotIndex=i;
    updateSlots();
    id('slot').children[i]?.focus({preventScroll:true});
  };
  if (button.childElementCount && slotTargets.get(button) === slot.target) {
    button.lastElementChild.textContent = slot.name;
    return;
  }
  slotTargets.set(button,slot.target);
  const marker = document.createElement('span');
  marker.className = 'slot-mark';
  marker.setAttribute('aria-hidden','true');
  marker.textContent = slot.target ? '▦' : '+';
  const name = document.createElement('span');
  name.className='slot-title';
  name.textContent = slot.name;
  button.replaceChildren(marker,name);
  // edit() queues the new canvas immediately after controls(). Wait for that
  // commit before requesting the pixels for a newly bound application.
  if (slot.target) queueMicrotask(async () => {
    try {
      await saving;
      if (!marker.isConnected) return;
      const bytes = await invoke('front_icon',{target:slot.target});
      if (!marker.isConnected) return;
      if (bytes?.byteLength !== 64*64*4) return slotTargets.delete(button);
      marker.replaceWith(iconCanvas(bytes));
    } catch { if (marker.isConnected) slotTargets.delete(button); }
  });
}

function updateSlots() {
  const w = cfg?.widgets[selected];
  const wheel = w?.metric === 'wheel';
  const binding = !square && tool === 'layers' && (wheel || w?.metric === 'shortcut');
  id('bindings').hidden = !binding;
  id('appearance').hidden = !w;
  if (id('appearance').dataset.type!==w?.metric) {
    id('appearance').dataset.type=w?.metric||'';
    id('appearance').setAttribute('aria-expanded','false');
  }
  page.classList.toggle('binding',binding);
  if (!binding || !wheel || cfg.background_only) setExpanded(false);
  if (!binding) return;
  id('order').hidden = !wheel;
  id('bindings').classList.toggle('single',!wheel);
  const slots = w.slots;
  slotIndex = clamp(slotIndex,0,slots.length-1);
  const slot = slots[slotIndex];
  slots.forEach(updateSlotButton);
  const row = id('slot');
  while (row.childElementCount > slots.length) row.lastElementChild.remove();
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
  const hint = wheel ? '按顺时针排列，最多 8 项。长按轮盘滑向应用，松开启动，滑回中心取消。' : '实物屏按下高亮，滑出取消。绿勾已发送，红叉失败，橙色加号未绑定。';
  id('gesture').textContent = hint + (cfg.touch ? '' : ' 在「设备」启用触控后生效。') + ' 预览不会启动程序。选中后可拖动。';
}

function initSlots() {
  const current = () => cfg.widgets[selected].slots;
  id('appearance').onclick = () => {
    const open = id('appearance').getAttribute('aria-expanded') !== 'true';
    id('appearance').setAttribute('aria-expanded',String(open));
    if (open) id('typography').scrollIntoView({block:'nearest'});
  };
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
  ({fit,widget,template}=createTemplates(defaults,width,height));
  page.classList.toggle('square',square);
  id('dimensions').textContent = width + ' × ' + height;
  id('canvas').width = width;
  id('canvas').height = height;
  id('canvas').setAttribute('aria-label', id('dimensions').textContent + ' 实时预览');
  id('width').max = width;
  id('height').max = height;
  id('x').max = width-32;
  id('y').max = height-20;
  id('classic').hidden = id('free').hidden = id('correction').hidden = !square;
  id('monitor').hidden=square;
  if (square) {
    const view=viewId;
    id('swap').disabled=true;
    invoke('get_state').then(({config})=>{
      if (view!==viewId) return;
      id('swap').checked=config.swap_rb;
      id('swap').disabled=false;
    }).catch(err=>{ if(view===viewId) note(err,true); });
  }
  for (const el of page.querySelectorAll('[data-touch]')) el.hidden = square;
  id('usb').textContent = square ? '374A:A005' : '345F:9132 · MI_03';
  id('resolution').textContent = square ? '480 × 480' : '横向 960 × 360　物理 360 × 960';
  id('sleep-hint').textContent = square ? '睡眠前发送黑帧，背光可能仍亮。唤醒时恢复之前的输出。' : '睡眠前关闭显示，唤醒后重新连接。已暂停的屏幕保持暂停。';
  id('metric').replaceChildren(...Object.entries(label).filter(([k]) => !square || !interactive.includes(k)).map(([k, v]) => new Option(v, k)));
  measured = null;
  rate = '';
  pendingInput = null;
  const panel = session();
  panel.recovered = null;
  ({selected,slotIndex,clipboard} = panel);
  id('snap').checked = panel.snap;
  id('appearance').dataset.type = panel.appearance?.type ?? '';
  id('appearance').setAttribute('aria-expanded',String(!!panel.appearance?.open));
  id('title').value = panel.title;
  projects.reset();
  tools(panel.tool);
  controls();
  note('');
}

export async function initFront(studio,finishClassic,onChange) {
  async function show(wantSquare, mode = studio) {
    if (switching || drag || projection.busy()) return;
    switching = true;
    crop.close();
    page.inert = cooler.inert = true;
    try {
      await saving;
      if (page.hidden) await finishClassic();
      if (mode !== studio) {
        await invoke('square_mode',{studio:mode});
        studio = mode;
      }
      if (cfg && isFrontPage()) {
        rememberScroll();
        Object.assign(session(),{
          selected, slotIndex, tool, clipboard, title:id('title').value, snap:id('snap').checked,
          appearance:{
            type:id('appearance').dataset.type,
            open:id('appearance').getAttribute('aria-expanded')==='true',
          },
        });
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
        projects.refresh();
      }
      page.hidden = classic;
      document.getElementById('sync-status').hidden = !classic;
      cooler.hidden = !classic;
      frontTab.setAttribute('aria-pressed',String(!wantSquare));
      coolerTab.setAttribute('aria-pressed',String(wantSquare));
      page.scrollTop = 0;
      await onChange();
      if (!classic) restoreScroll();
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
  for (const key of ['undo','redo']) id(key).onclick = () => undo(key);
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
  id('swap').onchange=async e=>{
    const field=e.target, view=viewId;
    field.disabled=true;
    try {
      await invoke('square_swap_rb',{enabled:field.checked});
      if (view===viewId) note('通道校准已保存');
    } catch(err) {
      if (view===viewId) {field.checked=!field.checked;note(err,true);}
    } finally { if(view===viewId) field.disabled=false; }
  };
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
