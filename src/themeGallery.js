import {confirmAction} from './decisions.js';

const id = key=>document.getElementById('front-'+key);
export function createGallery({active, session, request, edit, apply, note, blocked,
  currentTool, tools, restoreScroll, viewId, revision, stockMedia}) {
  let themeCards = [];
  let themeRequest = 0;
  const themeTab = document.querySelector('[data-tool="themes"]');
  function activeTheme() {
    const cfg=active();
    return themeCards.find(card => cfg.theme === card.id);
  }

  function syncTheme() {
    const cfg=active();
    const current = activeTheme();
    id('reset-theme').hidden = !current;
    const custom = !!current && !stockMedia();
    id('frame').hidden = !custom;
    id('media-help').hidden = custom;
    id('frame-name').textContent = current?.name || '';
    id('frame-opacity').value = cfg.frame_opacity ?? 100;
    id('frame-opacity').disabled = !!cfg.background_only;
    const widgetMotion = !!current?.widget_motion && !cfg.background_only;
    id('motion').disabled = !widgetMotion && (!current?.animated || custom);
    id('motion').checked = widgetMotion ? cfg.theme_motion !== false :
      !!current?.animated && !custom && cfg.background.endsWith('.gif');
    id('motion').parentElement.title = widgetMotion ? '控制主题控件动效，保留背景与实时读数' :
      id('motion').disabled ? '当前画面没有可切换的主题动效' : '关闭动态背景后保留实时读数';
    for (const b of id('gallery').children) {
      b.setAttribute('aria-pressed',String(b.dataset.id === current?.id));
    }
    if (current && !custom) id('name').textContent = '内置主题 · '+current.name;
  }

  async function loadGallery() {
    const view = viewId();
    themeCards = [];
    const panel=session();
    id('query').value=panel.query||'';
    id('filter').value=panel.filter||'all';
    themeTab.hidden = true;
    id('gallery').replaceChildren();
    id('motion').checked = true;
    const list = await request('builtin_themes');
    if (view !== viewId()) return;
    themeCards = list;
    themeTab.hidden = !themeCards.length;
    id('theme-count').textContent = themeCards.length+' 款主题';
    syncTheme();
    if (currentTool() === 'themes') {
      if (!themeCards.length) return tools('templates');
      renderGallery();
      restoreScroll();
    }
  }

  async function applyTheme(card, reset = false) {
    const cfg=active();
    if (!card || blocked()) return;
    // Any later choice supersedes a pending request, even reselect or cancel.
    const ticket=++themeRequest;
    if (card.id === cfg.theme && !reset) {
      note('已保留当前编辑。更新布局请点「恢复主题默认」');
      return;
    }
    const view = viewId(), seq = revision();
    try {
      const src=[...id('gallery').children].find(b=>b.dataset.id===card.id)?.querySelector('img')?.src;
      if (!await confirmAction((reset?'恢复主题默认 · ':'预览 · ')+card.name,
            '将替换本屏背景、控件和应用绑定。保留亮度、触控和输出设置。'+
            (cfg.touch?'实物触控已开启，请注意新按键的位置。':'')+'可撤销。','应用到本屏',src)) return;
      if (ticket!==themeRequest || view!==viewId() || seq!==revision() || blocked()) return;
      const next = await request('builtin_scene',{id:card.id,animated:!reset || id('motion').disabled || id('motion').checked});
      if (ticket!==themeRequest || view!==viewId() || seq!==revision() || blocked() || next.square!==cfg.square) return;
      apply({...next,brightness:cfg.brightness});
    } catch(err) { if (ticket===themeRequest && view===viewId()) note(err,true); }
  }

  id('reset-theme').onclick = () => applyTheme(activeTheme(),true);

  function filterGallery() {
    const panel=session();
    panel.query=id('query').value;
    panel.filter=id('filter').value;
    const q=panel.query.trim().toLocaleLowerCase();
    let count=0;
    for (const button of id('gallery').children) {
      const card=themeCards.find(item=>item.id===button.dataset.id);
      const show=card && (card.name+' '+card.id).toLocaleLowerCase().includes(q) &&
        ({all:true, motion:card.animated, widgets:card.widget_motion, static:!card.animated&&!card.widget_motion})[panel.filter];
      button.hidden=!show;
      if (show) count++;
    }
    id('empty').hidden=!!count;
    id('theme-count').textContent=count+' 款主题';
  }
  id('query').oninput=filterGallery;
  id('filter').onchange=filterGallery;

  function renderGallery() {
    const cfg=active();
    const view = viewId();
    const ordered=themeCards.slice().sort((a,b)=>Number(b.id===cfg.theme)-Number(a.id===cfg.theme));
    for (const card of ordered) {
      const b = document.createElement('button'), image = new Image(), title = document.createElement('span');
      image.alt = '';
      image.loading = 'lazy';
      b.dataset.id = card.id;
      title.textContent = b.title = card.name;
      b.setAttribute('aria-label',card.name);
      b.append(image,title);
      if (card.animated || card.widget_motion) {
        const tag = document.createElement('small');
        tag.textContent = card.widget_motion ? '控件动效' : '动态';
        b.append(tag);
      }
      id('gallery').append(b);
      request('builtin_thumbnail',{id:card.id}).then(bytes => {
        if (view !== viewId() || !bytes.byteLength) return;
        const reader = new FileReader();
        reader.onload = () => { image.src = reader.result; };
        reader.readAsDataURL(new Blob([bytes],{type:'image/jpeg'}));
      }).catch(err => { if(view===viewId()) note(err,true); });
      b.onclick = () => applyTheme(card);
    }
    syncTheme();
    filterGallery();
  }

  id('motion').onchange = () => {
    const cfg=active();
    const current = activeTheme();
    if (!current || id('motion').disabled) return;
    edit(() => {
      cfg.theme_motion = id('motion').checked;
      if (current.animated && stockMedia()) {
        cfg.background = 'builtin://'+current.id+(cfg.theme_motion?'.gif':'.png');
      }
    });
  };
  return {activeTheme, syncTheme, loadGallery, renderGallery, themeTab};
}
