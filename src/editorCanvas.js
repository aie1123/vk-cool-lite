import { acceptsShortcuts, beginPointer } from './editorInput.js';

const bounds = ['x','y','width','height'];
const clamp = (value,min,max) => Math.max(min,Math.min(max,Math.round(value)));

function anchors(widgets, current, axis, max) {
  const points = [0,max/2,max];
  for (const w of widgets) {
    if (w===current) continue;
    const span = axis==='x' ? w.width : w.height;
    points.push(w[axis],w[axis]+span/2,w[axis]+span);
  }
  return points;
}

function snap(pos, size, max, points, guide, style, enabled) {
  guide.hidden = true;
  let closest = 5, point;
  if (enabled) for (const a of points) for (const d of [0,size/2,size]) {
    const diff = a-d-pos;
    if (Math.abs(diff)<Math.abs(closest)) { closest = diff; point = a; }
  }
  if (point!==undefined && pos+closest>=0 && pos+closest<=max-size) {
    guide.style[style] = point*100/max+'%';
    guide.hidden = false;
    pos += closest;
  }
  return clamp(pos,0,max-size);
}

function inside(handle, e) {
  const r = handle.getBoundingClientRect();
  return e.clientX>=r.left && e.clientX<r.right && e.clientY>=r.top && e.clientY<r.bottom;
}

// Widget identity persists through field changes and sorting. Reusing the
// button keeps focus and pointer capture intact while inputs commit on blur.
export function createCanvas({id, state, title, isLauncher, select, capture, commit}) {
  const box = id('handles'), buttons = new WeakMap();
  const guideX = id('guide-x'), guideY = id('guide-y');

  function position(handle,w) {
    const {width,height} = state();
    Object.assign(handle.style,{left:w.x*100/width+'%',top:w.y*100/height+'%',
      width:w.width*100/width+'%',height:w.height*100/height+'%'});
  }
  function choose(handle,w) {
    const index = state().widgets.indexOf(w);
    if (index<0) return;
    box.querySelector('.selected')?.classList.remove('selected');
    handle.classList.add('selected');
    select(index);
  }

  // Movement updates the inspector and handles only. Configuration, history
  // and the output device see a single transaction on pointerup.
  function start(e,handle,w) {
    if (state().busy) return;
    const cancel = beginPointer(e,handle,finish);
    if (!cancel) return;
    const {width,height,widgets,active} = state();
    const launcher = isLauncher(w.metric), tap = launcher && active!==w;
    let pressed = launcher, cancelled = false;
    if (launcher) handle.classList.add('pressing');
    else choose(handle,w);
    const resize = e.target===handle.firstElementChild;
    const xs = anchors(widgets,w,'x',width), ys = anchors(widgets,w,'y',height);
    const draft = {x:w.x,y:w.y,width:w.width,height:w.height};
    const rect = box.getBoundingClientRect();
    capture({cancel});
    handle.onpointermove = move => {
      if (move.pointerId!==e.pointerId || !handle.hasPointerCapture(e.pointerId)) return;
      if (tap) {
        if (!inside(handle,move)) {
          cancelled = true;
          handle.classList.remove('pressing');
        }
        return;
      }
      const dx = move.clientX-e.clientX, dy = move.clientY-e.clientY;
      if (pressed) {
        if (Math.hypot(dx,dy)<4) return;
        handle.classList.remove('pressing');
        pressed = false;
      }
      const x = dx*width/rect.width, y = dy*height/rect.height;
      if (resize) {
        draft.width = clamp(w.width+x,w.metric==='system_keys'?200:32,width-w.x);
        draft.height = clamp(w.height+y,w.metric==='system_keys'?36:20,height-w.y);
      } else {
        const align = id('snap').checked && !move.altKey;
        draft.x = snap(w.x+x,w.width,width,xs,guideX,'left',align);
        draft.y = snap(w.y+y,w.height,height,ys,guideY,'top',align);
      }
      position(handle,draft);
      for (const k of bounds) id(k).value = draft[k];
    };
    function finish(up) {
      handle.onpointermove = null;
      handle.classList.remove('pressing');
      capture(null);
      guideX.hidden = guideY.hidden = true;
      if (tap) {
        if (up && !cancelled && inside(handle,up)) choose(handle,w);
      } else if (up && state().active===w && bounds.some(k=>draft[k]!==w[k])) {
        commit(w,draft);
      } else {
        position(handle,w);
        if (state().active===w) for (const k of bounds) id(k).value=w[k];
      }
    }
  }

  function button(w) {
    if (buttons.has(w)) return buttons.get(w);
    const handle = document.createElement('button');
    buttons.set(w,handle);
    handle.append(document.createElement('i'));
    handle.onclick = e => { if (!e.detail && !state().busy) choose(handle,w); };
    handle.onkeydown = e => {
      const {busy,active} = state();
      if (busy || !active || active===w || !acceptsShortcuts(e)) return;
      if (e.key.startsWith('Arrow') || e.key==='Delete' || (e.ctrlKey && e.key.toLowerCase()==='d')) choose(handle,w);
    };
    handle.onpointerdown = e => start(e,handle,w);
    return handle;
  }

  return function handles() {
    const {widgets,selected,active} = state();
    const hadFocus = box.contains(document.activeElement);
    widgets.forEach((w,index) => {
      const handle = button(w);
      position(handle,w);
      handle.title = title(w);
      handle.classList.toggle('selected', index===selected);
      handle.classList.toggle('launcher', isLauncher(w.metric));
      handle.setAttribute('aria-pressed',String(active===w));
      if (box.children[index]!==handle) box.insertBefore(handle,box.children[index] || null);
    });
    while (box.childElementCount>widgets.length) box.lastElementChild.remove();
    if (hadFocus) box.children[selected]?.focus({preventScroll:true});
  };
}
