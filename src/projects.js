import { confirmAction, promptDialog } from './decisions.js';

const el = key => document.getElementById('front-' + key);
const media = scene => scene.background?.split(/[/\\]/).pop() || '纯色背景';
const description = scene => '背景素材　' + media(scene) + '\n控件数量　' + scene.widgets.length;

export function createProjects({request, active, apply, note, showLibrary}) {
  // Every visit owns its own snapshot, including the version used to confirm writes.
  let page;
  const current = () => page.items[el('list').value];
  function controls() {
    const ready = page.ready && !page.busy;
    for (const id of ['store','save-as','import']) el(id).disabled = !ready;
    el('reload').disabled = page.busy;
    for (const id of ['list','load','delete','export']) el(id).disabled = !ready || !current();
    el('project-info').textContent = page.busy ? '正在读取方案库…' : !page.ready ? '方案库不可用，请重试' :
      current() ? description(current()).replace('\n','　·　') : '还没有本屏方案，可先另存当前画面。';
  }
  function reset() {
    page = {items:Object.create(null), version:null, ready:false, busy:false};
    el('list').replaceChildren();
    controls();
  }
  async function refresh(name=null, cfg=null, overwrite=false) {
    const owner=page;
    if (owner.busy || (name && !owner.ready)) return false;
    owner.busy=true;
    controls();
    try {
      const result = await request('front_library', {
        name, cfg, expectedVersion:overwrite ? owner.version : null
      });
      if (page !== owner) return false;
      owner.items=Object.assign(Object.create(null),result.items);
      owner.version=result.version;
      owner.ready=true;
      const list=el('list'), previous=list.value;
      list.replaceChildren(...Object.keys(owner.items).map(key=>new Option(key,key)));
      if (cfg) list.value=name;
      else if (owner.items[previous]) list.value=previous;
      return true;
    } catch(err) {
      if (page === owner) {
        owner.ready=false;
        note(String(err)+'，请刷新方案库后重试',true);
      }
      return false;
    } finally {
      owner.busy=false;
      if (page===owner) controls();
    }
  }
  async function store(owner) {
    const scene=structuredClone(active());
    const input=el('title');
    input.value='';
    input.setCustomValidity('');
    if (!await promptDialog(el('save-dialog')) || owner!==page) return;
    const name=input.value.trim();
    if (!name) return;
    const overwrite=Object.hasOwn(owner.items,name);
    if (overwrite && !await confirmAction('已有同名方案','覆盖「'+name+'」的背景、控件和本机绑定？旧版本将被替换。','覆盖')) return;
    if (owner===page && await refresh(name,scene,overwrite)) {
      showLibrary();
      note('已另存「'+name+'」');
    }
  }
  async function exportScene(owner, title, scene) {
    const snapshot=structuredClone(scene);
    if (await confirmAction('核对导出内容',title+'\n'+description(snapshot)+
        '\n\n将打包背景文件，不包含应用启动目标。','选择导出位置') && owner===page) {
      if (await request('front_bundle',{cfg:snapshot}) && owner===page) note('已导出'+title+'和素材');
    }
  }
  function action(id, fn) {
    el(id).onclick=async()=>{
      const owner=page;
      try { await fn(owner); }
      catch(err) { if (owner===page) note(err,true); }
    };
  }
  el('list').onchange=controls;
  el('title').oninput=e=>e.target.setCustomValidity(e.target.value.trim()?'':'请输入方案名称');
  action('reload',()=>refresh());
  action('store',store);
  action('save-as',store);
  action('load',async owner=>{
    const scene=current();
    if (!scene || scene.square!==active().square) return;
    const text='「'+el('list').value+'」\n'+description(scene)+'\n将替换本屏背景、控件、应用绑定和亮度（'+scene.brightness+'%）。'
      +(active().touch?'\n实物触控已开启，请留意新按键的位置。':'')+'\n保留当前输出与触控开关，可撤销。';
    if (await confirmAction('应用到本屏',text,'应用到本屏') && page===owner) apply(scene);
  });
  action('delete',async owner=>{
    const name=el('list').value;
    if (await confirmAction('删除方案','从本屏方案库移除「'+name+'」？保留当前显示和原始素材。','删除') &&
        owner===page && await refresh(name,null,true)) {
      el('title').value='';
      note('方案已删除');
    }
  });
  action('import',async owner=>{
    const scene=await request('front_bundle',{cfg:null});
    if (!scene || page!==owner || active().square!==scene.square) return;
    let i=1;
    while (Object.hasOwn(owner.items,'导入方案 '+i)) i++;
    if (await refresh('导入方案 '+i,scene)) note('已加入方案库，点「应用到本屏」后生效');
  });
  action('export',owner=>exportScene(owner,'方案「'+el('list').value+'」',current()));
  action('export-live',owner=>exportScene(owner,'当前画面',active()));
  return {reset, refresh};
}
