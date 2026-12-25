// A numeric input fires change after pointerdown. Commit it while the old
// selection still owns the field, then focus the handle without moving the page.
export function beginPointer(event, handle, finish) {
  if (event.button !== 0 || !event.isPrimary) return;
  event.preventDefault();
  handle.focus({preventScroll:true});
  if (!handle.isConnected) return;
  const pointer = event.pointerId;
  handle.setPointerCapture(pointer);
  const listeners = new AbortController();
  const options = {capture:true, signal:listeners.signal};
  const end = up => {
    if (listeners.signal.aborted) return;
    listeners.abort();
    if (handle.hasPointerCapture(pointer)) handle.releasePointerCapture(pointer);
    finish(up);
  };
  const cancel = () => end(null);
  // A lost capture may target document if the handle was removed. Commit
  // exclusively on pointerup; any interrupted gesture rolls back.
  for (const type of ['pointerup','pointercancel','lostpointercapture']) {
    window.addEventListener(type,e => {
      if (e.pointerId === pointer) end(type==='pointerup' ? e : null);
    },options);
  }
  window.addEventListener('blur',cancel,{signal:listeners.signal});
  document.addEventListener('visibilitychange',() => { if (document.hidden) cancel(); },options);
  window.addEventListener('keydown',e => {
    if (e.key==='Escape') {
      e.preventDefault();
      e.stopImmediatePropagation();
      cancel();
    }
  },options);
  return cancel;
}

export function acceptsShortcuts(event) {
  return !event.isComposing && !event.target.isContentEditable &&
    !event.target.matches('input,select,textarea') && !document.querySelector('dialog[open]');
}

export function historyShortcut(event) {
  if (!event.ctrlKey || event.altKey) return;
  switch (event.key.toLowerCase()) {
    case 'z': return event.shiftKey ? 'redo' : 'undo';
    case 'y': return 'redo';
  }
}

// Keep the snapshot and its selection together. Editors choose the snapshot
// scope (a classic group layout, or a complete free-layout canvas).
export function editHistory(limit) {
  let past = [], future = [];
  return {
    get canUndo() { return past.length>0; },
    get canRedo() { return future.length>0; },
    record(before) {
      past.push(before);
      if (past.length>limit) past.shift();
      future.length = 0;
    },
    step(direction, capture) {
      const [from,to] = direction==='redo' ? [future,past] : [past,future];
      if (!from.length) return;
      to.push(capture(from.at(-1)));
      return from.pop();
    },
    // Entries are immutable after each edit. Save the two short lists only,
    // and restore both if an asynchronous write (including undo/redo) fails.
    checkpoint() { return {past:past.slice(),future:future.slice()}; },
    rollback(saved) {
      past = saved?.past.slice() ?? [];
      future = saved?.future.slice() ?? [];
    },
  };
}
