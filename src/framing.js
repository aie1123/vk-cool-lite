import {beginPointer} from './editorInput.js';

const id=key=>document.getElementById('front-'+key);

// pan is the fraction of the available slack, not a fraction of the panel.
// The sign changes between an image larger than the panel and a letterboxed image.
function pan(view, source, rect, dx, dy) {
  const {width,height}=id('canvas');
  const scale=(view.fit==='cover'?Math.max:Math.min)(width/source[0],height/source[1])*view.zoom/100;
  function offset(delta, viewport, pixels, original, from) {
    const slack=pixels-Math.max(1,Math.round(original*scale));
    return slack ? Math.max(-100,Math.min(100,Math.round(from+200*delta*pixels/viewport/slack))) : from;
  }
  return {...view,pan_x:offset(dx,rect.width,width,source[0],view.pan_x),
    pan_y:offset(dy,rect.height,height,source[1],view.pan_y)};
}

export function framing({read, view, commit, lock, note, release}) {
  const trigger=id('reframe'), stage=id('stage');
  let session;
  function close() {
    const last=session;
    if (!last) return;
    session=null;
    last.cancel?.();
    id('page').classList.remove('reframe');
    trigger.setAttribute('aria-pressed','false');
    trigger.disabled=false;
    release();
  }
  function reflect(draft) {
    for (const axis of ['x','y']) {
      const value=draft['pan_'+axis];
      id('pan_'+axis).value=value;
      id('p'+axis).textContent=value;
    }
  }
  async function draw(owner) {
    if (owner.pending) return;
    owner.pending=true;
    try {
      let request;
      do {
        request=owner.draft;
        const bytes=await read(request);
        if (session!==owner) return;
        const canvas=id('canvas');
        if (bytes.byteLength!==8+canvas.width*canvas.height*4) throw new Error('取景帧尺寸异常');
        const header=new DataView(bytes);
        owner.source=[header.getUint32(0,true),header.getUint32(4,true)];
        if (!owner.source.every(Boolean)) throw new Error('无法读取素材分辨率');
        const pixels=new Uint8ClampedArray(bytes,8);
        canvas.getContext('2d').putImageData(new ImageData(pixels,canvas.width,canvas.height),0,0);
      } while (request!==owner.draft);
    } catch(err) {
      if (session===owner) {close();note(err,true);}
    } finally {owner.pending=false;}
  }
  trigger.onclick=async()=>{
    if (session) {close();return;}
    const owner=session={draft:{...view()}};
    trigger.disabled=true;
    await draw(owner);
    if (session!==owner) return;
    trigger.disabled=false;
    trigger.setAttribute('aria-pressed','true');
    id('page').classList.add('reframe');
    note('拖动背景取景，松开保存，Esc 取消。没有可移动空间时请先放大。');
  };
  stage.addEventListener('pointerdown',event=>{
    const owner=session;
    if (!owner?.source || owner.cancel) return;
    const rect=stage.getBoundingClientRect(), original={...view()};
    function move(e) {
      if (event.pointerId!==e.pointerId) return;
      owner.draft=pan(original,owner.source,rect,e.clientX-event.clientX,e.clientY-event.clientY);
      reflect(owner.draft);
      draw(owner);
    }
    const cancel=beginPointer(event,stage,up=>{
      stage.removeEventListener('pointermove',move);
      owner.cancel=null;
      lock(null);
      if (owner!==session) return;
      if (!up) {
        owner.draft=original;
        reflect(original);
        draw(owner);
        return;
      }
      const next=owner.draft;
      close();
      if (next.pan_x!==original.pan_x || next.pan_y!==original.pan_y) commit(next);
    });
    if (!cancel) return;
    owner.cancel=cancel;
    lock({cancel});
    stage.addEventListener('pointermove',move);
  });
  window.addEventListener('keydown',e=>{
    if (session && !session.cancel && e.key==='Escape') close();
  });
  return {close,active:()=>!!session};
}
