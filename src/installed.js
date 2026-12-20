import { invoke } from '@tauri-apps/api/core';
import './installed.css';

const el = key => document.getElementById('app-'+key);

export function iconCanvas(bytes) {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 64;
  canvas.setAttribute('aria-hidden','true');
  canvas.getContext('2d').putImageData(new ImageData(new Uint8ClampedArray(bytes),64,64),0,0);
  return canvas;
}

// Only visible rows request shell artwork. Discard the cache when the picker closes.
export function chooseInstalled(current) {
  const dialog = el('dialog'), query = el('query'), list = el('list');
  const filters = [...el('types').querySelectorAll('button')];
  const confirm = el('confirm');
  if (dialog.open) return;
  let entries = [], kind = 'all', selected, result, loading = false, saving = false;
  const art = new Map();
  const observer = new IntersectionObserver(changes=>{
    for (const {target,isIntersecting} of changes) {
      if (!isIntersecting || !target.isConnected) continue;
      observer.unobserve(target);
      const id = target.dataset.id;
      if (!art.has(id)) art.set(id,invoke('installed_icon',{target:id}).catch(()=>null));
      art.get(id).then(bytes=>{
        if (dialog.open && target.isConnected && bytes?.byteLength===64*64*4) {
          target.replaceWith(iconCanvas(bytes));
        }
      });
    }
  },{root:list,rootMargin:'48px'});

  function updateSelection() {
    for (const b of list.querySelectorAll('button')) {
      b.setAttribute('aria-pressed',String(b.dataset.target===selected?.target));
    }
    confirm.disabled = !selected || saving;
    const status = el('selected');
    status.textContent = selected ? selected.name : '选择应用后确认绑定，不会启动应用';
    status.title = selected?.target || '';
    status.classList.remove('error');
  }
  function render() {
    observer.disconnect();
    list.replaceChildren();
    list.scrollTop = 0;
    for (const b of filters) b.setAttribute('aria-pressed',String(b.dataset.kind===kind));
    const term = query.value.trim().toLowerCase();
    const shown = entries.filter(app=>(kind==='all'||app.packaged===(kind==='store')) &&
      (app.name+' '+app.target).toLowerCase().includes(term));
    if (!shown.includes(selected)) selected = null;
    el('count').textContent = loading ? '读取中…' : shown.length+' 项';
    if (!shown.length) {
      const hint = document.createElement('p');
      hint.textContent = loading ? '正在读取 Windows 应用列表…' :
        entries.length ? '没有匹配的应用，请更换关键词或选择「全部」' : '未找到应用，请刷新或使用「选择文件…」';
      list.append(hint);
    }
    for (const app of shown) {
      const button = document.createElement('button');
      button.type = 'button';
      button.dataset.target = app.target;
      button.title = app.name+' · '+app.target.replace(/^app:/,'');
      const glyph = document.createElement('span');
      glyph.dataset.id = app.target;
      glyph.setAttribute('aria-hidden','true');
      glyph.textContent = Array.from(app.name)[0];
      const name = document.createElement('span');
      name.textContent = app.name;
      const type = document.createElement('small');
      type.textContent = app.packaged ? '商店应用' : '桌面程序';
      button.append(glyph,name,type);
      button.onclick = () => { selected = app; updateSelection(); };
      list.append(button);
      observer.observe(glyph);
    }
    updateSelection();
  }
  async function refresh() {
    loading = true;
    entries = [];
    art.clear();
    el('reload').disabled = true;
    render();
    try {
      const items = await invoke('installed_apps');
      if (!dialog.open || dialog.onclose!==closed) return;
      entries = items.sort((a,b)=>a.name.localeCompare(b.name,'zh-CN',{numeric:true}));
      selected = entries.find(app=>app.target===current);
      loading = false;
      render();
      list.querySelector('[aria-pressed=true]')?.scrollIntoView({block:'nearest'});
    } catch (error) {
      if (!dialog.open || dialog.onclose!==closed) return;
      loading = false;
      render();
      el('selected').textContent = String(error);
      el('selected').classList.add('error');
    } finally {
      if (dialog.onclose===closed) el('reload').disabled = false;
    }
  }
  let finish;
  const chosen = new Promise(resolve=>{ finish=resolve; });
  function closed() {
    observer.disconnect();
    art.clear();
    list.replaceChildren();
    query.oninput = dialog.onclose = dialog.oncancel = confirm.onclick = null;
    for (const b of [...filters,el('cancel'),el('reload')]) b.onclick=null;
    finish(result);
  }
  dialog.onclose = closed;
  dialog.oncancel = e=>{ if (saving) e.preventDefault(); };
  el('cancel').onclick = ()=>dialog.close();
  el('reload').onclick = refresh;
  query.value = '';
  query.oninput = render;
  for (const b of filters) b.onclick = ()=>{ kind=b.dataset.kind; render(); };
  confirm.onclick = async ()=>{
    if (!selected || saving) return;
    saving = true;
    dialog.inert = true;
    confirm.textContent = '绑定中…';
    try {
      result = await invoke('approve_installed_application',{target:selected.target});
      dialog.close();
    } catch (error) {
      el('selected').textContent = String(error);
      el('selected').classList.add('error');
    } finally {
      saving = false;
      dialog.inert = false;
      confirm.textContent = '确认绑定';
    }
  };
  dialog.showModal();
  refresh();
  return chosen;
}
