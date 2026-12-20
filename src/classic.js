import { invoke } from '@tauri-apps/api/core';
import './classic.css';

const id = name => document.getElementById('classic-' + name);
const keys = ['cpu','gpu','ram','clock'];
const clamp = (v,lo,hi) => Math.min(hi,Math.max(lo,Math.round(v)));
const size = 480;
const normal = () => ({position:null,scale:100,alpha:100,panel:null});
const defaults = () => Object.fromEntries(keys.map(k => [k,normal()]));

// The Rust compositor returns the actual hit rectangles with the pixel data.
// Converting RGB565 here avoids sending four bytes per pixel over IPC.
const colors = new Uint32Array(65536);
for (let i=0;i<colors.length;i++) {
  const r=i>>11, g=(i>>5)&63, b=i&31;
  colors[i]=0xff000000 | ((b<<3|b>>2)<<16) | ((g<<2|g>>4)<<8) | (r<<3|r>>2);
}

export function classicEditor(state,save,visible,onError) {
  const ctx = document.getElementById('preview-canvas').getContext('2d',{alpha:false});
  const frame = ctx.createImageData(size,size);
  const pixels = new Uint32Array(frame.data.buffer);
  const handles = {}, boxes = {}, histories = {classic_builtin:[],classic_media:[]};
  const choices = Array.from(id('inspector').querySelectorAll('[data-choose]'));
  const panelKey = () => state.media_kind === 'builtin' ? 'classic_builtin' : 'classic_media';
  const layout = () => state[panelKey()] ??= defaults();
  const item = () => layout()[selected];
  const history = () => histories[panelKey()];
  let selected='cpu', drag, sliderStart, drawing=false, pending=false, revision=0;

  function drawBox(k,b) {
    const el=handles[k];
    el.hidden=!b.w;
    Object.assign(el.style,{left:b.x*100/size+'%',top:b.y*100/size+'%',
      width:b.w*100/size+'%',height:b.h*100/size+'%'});
    el.classList.toggle('active',selected===k && !id('inspector').hidden);
  }

  async function preview() {
    if (!visible() || document.hidden) return;
    if (drawing) { pending=true; return; }
    drawing=true;
    const seq=revision;
    try {
      const bytes=await invoke('get_preview_frame',{draft:structuredClone(state)});
      if (!visible() || seq!==revision) return;
      if (bytes.byteLength!==32+size*size*2) throw new Error('经典表盘预览尺寸异常');
      const data=new Uint16Array(bytes);
      for (let i=0;i<pixels.length;i++) pixels[i]=colors[data[i+16]];
      ctx.putImageData(frame,0,0);
      keys.forEach((k,i)=>{
        const [x,y,w,h]=data.subarray(i*4,i*4+4);
        boxes[k]={x,y,w,h};
        drawBox(k,boxes[k]);
      });
      fields();
    } catch(error) { onError(String(error)); }
    finally {
      drawing=false;
      if (pending) {pending=false;requestAnimationFrame(preview);}
    }
  }
  function refresh() { revision++; preview(); }

  function fields() {
    if (id('inspector').hidden) return;
    const b=boxes[selected], s=item();
    const builtin=panelKey()==='classic_builtin', dial=builtin && selected==='clock';
    const panel=dial ? ({daylight:90,sky:93,aurora:59})[state.builtin_theme] ?? 100 :
      builtin && !['aurora','precision'].includes(state.builtin_theme) ? 85 : 76;
    id('kind').textContent=builtin?'内置主题':'自定义媒体';
    id('ink').textContent=dial?'文字与指针':'文字';
    id('scale').max=dial?142:200;
    for(const btn of choices) {
      const k=btn.dataset.choose;
      btn.setAttribute('aria-pressed',String(k===selected));
      btn.disabled=!boxes[k]?.w;
    }
    for(const k of ['x','y','scale','alpha','panel','reset','center']) id(k).disabled=!b?.w;
    id('undo').disabled=!history().length;
    const hidden=!b?.w;
    id('help').textContent=hidden?'先在下方开启要调整的监控项。':
      '拖动定位，右下角等比缩放，方向键微调。文字和底板的不透明度可分别调整。';
    id('help').classList.toggle('warn',hidden);
    if (hidden) return;
    for (const k of ['x','y']) {
      const field=id(k);
      field.max=size-(k==='x'?b.w:b.h);
      if (document.activeElement!==field || drag) field.value=b[k];
    }
    for (const k of ['scale','alpha','panel']) {
      const field=id(k);
      field.value=s[k]??panel;
      field.nextElementSibling.textContent=field.value+'%';
    }
  }
  function open(key) {
    selected=key;
    id('inspector').hidden=false;
    id('themes').hidden=true;
    id('edit').setAttribute('aria-pressed','true');
    keys.forEach(k=>handles[k].classList.toggle('active',k===selected));
    fields();
  }
  function close() {
    id('inspector').hidden=true;
    id('themes').hidden=false;
    id('edit').setAttribute('aria-pressed','false');
    for (const el of Object.values(handles)) el.classList.remove('active');
  }
  function commit(before) {
    if (JSON.stringify(before)===JSON.stringify(item())) return;
    history().push({key:selected,before});
    if (history().length>50) history().shift();
    fields();
    save();
  }
  function change(patch) {
    const before=structuredClone(item());
    Object.assign(item(),patch);
    commit(before);
    refresh();
  }
  function at(x,y,b) {
    return [clamp(x,0,size-b.w),clamp(y,0,size-b.h)];
  }
  function scaleAt(scale,b) {
    const value=clamp(scale,50,+id('scale').max);
    const ratio=value/b.scale;
    const dim={w:Math.round(b.w*ratio),h:Math.round(b.h*ratio)};
    Object.assign(item(),{scale:value,position:at(b.x,b.y,dim)});
  }
  for (const [i,k] of keys.entries()) {
    const el=document.createElement('button'), grip=document.createElement('i');
    handles[k]=el;
    el.dataset.classic=k;
    el.hidden=true;
    el.title=choices[i].textContent+' · 拖动定位，选中后拖动右下角缩放';
    el.setAttribute('aria-label',choices[i].textContent+' 控件');
    el.append(grip);
    // Match the compositor's paint order. A large dial sits below the pills.
    if (k==='clock') id('handles').prepend(el);
    else id('handles').append(el);
    el.onpointerdown=e=>{
      if (e.button!==0 || drag || sliderStart) return;
      open(k);
      el.setPointerCapture(e.pointerId);
      const screen=id('handles').getBoundingClientRect();
      drag={...boxes[k],key:k,pointer:e.pointerId,left:e.clientX,top:e.clientY,
        unit:size/screen.width,resize:e.target===grip,scale:item().scale,before:structuredClone(item())};
    };
    el.onpointermove=e=>{
      if (drag?.key!==k || e.pointerId!==drag.pointer) return;
      const dx=(e.clientX-drag.left)*drag.unit,dy=(e.clientY-drag.top)*drag.unit;
      if (!drag.moved && Math.hypot(dx,dy)<1) return;
      drag.moved=true;
      if (drag.resize) {
        const factor=1+(dx*drag.w+dy*drag.h)/(drag.w**2+drag.h**2);
        scaleAt(drag.scale*factor,drag);
      } else {
        item().position=at(drag.x+dx,drag.y+dy,drag);
        const [x,y]=item().position;
        drawBox(k,{...drag,x,y});
      }
      refresh();
    };
    el.onpointercancel=()=>{
      if (drag?.key===k) {layout()[k]=drag.before;drag=null;refresh();}
    };
    el.onlostpointercapture=e=>{
      if (drag?.key!==k || e.pointerId!==drag.pointer) return;
      const before=drag.before;
      drag=null;
      commit(before);
      refresh();
    };
    el.onkeydown=e=>{
      if (drag) return;
      if (e.key==='Enter' || e.key===' ') {e.preventDefault();open(k);return;}
      if (e.key==='Escape') {close();return;}
      const d={ArrowLeft:[-1,0],ArrowRight:[1,0],ArrowUp:[0,-1],ArrowDown:[0,1]}[e.key];
      if (!d) return;
      e.preventDefault();
      open(k);
      const b=boxes[k],step=e.shiftKey?10:1;
      const [x,y]=at(...(item().position??[b.x,b.y]),b);
      change({position:at(x+d[0]*step,y+d[1]*step,b)});
    };
    choices[i].onclick=()=>{open(k);el.focus();};
  }
  id('edit').onclick=()=>{
    if (id('inspector').hidden) open(boxes[selected]?.w ? selected : keys.find(k=>boxes[k]?.w) || 'cpu');
    else close();
  };
  id('done').onclick=close;
  id('reset').onclick=()=>change(normal());
  id('center').onclick=()=>{
    const b=boxes[selected];
    change({position:at((size-b.w)/2,(size-b.h)/2,b)});
  };
  id('undo').onclick=()=>{
    const action=history().pop();
    if (!action) return;
    layout()[action.key]=action.before;
    open(action.key);
    refresh();
    save();
  };
  for (const k of ['x','y']) id(k).onchange=()=>{
    const b=boxes[selected], field=id(k);
    const [x,y]=item().position??[b.x,b.y];
    const pos=at(k==='x'?+field.value:x,k==='y'?+field.value:y,b);
    field.value=pos[k==='x'?0:1];
    change({position:pos});
  };
  for (const k of ['scale','alpha','panel']) {
    const field=id(k);
    field.oninput=()=>{
      sliderStart??={...boxes[selected],scale:item().scale,before:structuredClone(item())};
      if (k==='scale') scaleAt(+field.value,sliderStart);
      else item()[k]=+field.value;
      field.nextElementSibling.textContent=field.value+'%';
      refresh();
    };
    field.onchange=()=>{
      if (!sliderStart) return;
      const before=sliderStart.before;
      sliderStart=null;
      commit(before);
    };
  }
  return {preview,refresh,close,busy:()=>!!(drag || sliderStart)};
}
