const {test}=require('node:test');
const assert=require('node:assert/strict');
const {editor}=require('./browser.cjs');

const confirm = p=>p.click('#decision-ok');
async function catalog(p,name) {
  await p.click('#front-catalog');
  await p.click('[data-tool='+name+']');
}
test('exporting a named scene packages only its own media and cannot change the editor',async t=>{
  const {page:p,errors}=await editor(t);
  await catalog(p,'library');
  await p.click('#front-export');
  assert.match(await p.innerText('#decision'),/demo.png/);
  await p.keyboard.press('Escape');
  assert.equal(await p.evaluate(()=>bundles.length),0);
  await p.click('#front-export');
  await confirm(p);
  await p.click('#front-export-live');
  assert.match(await p.innerText('#decision'),/live.png/);
  await confirm(p);
  await p.waitForFunction(()=>bundles.length===2);
  assert.deepEqual(await p.evaluate(()=>bundles.map(x=>x.background)),['demo.png','live.png']);
  assert.equal(await p.evaluate(()=>saved.background),'live.png');
  assert.deepEqual(errors,[]);
});

test('library is read-only until ready, replaces only after confirmation, rejects stale edits',async t=>{
  const {page:p,errors}=await editor(t);
  await p.evaluate(()=>window.hold=true);
  await p.click('#tab-cooler');await p.click('#tab-front');
  await catalog(p,'library');
  assert.equal(await p.isDisabled('#front-save-as'),true);
  await p.evaluate(()=>{window.hold=false;window.releaseLibrary();});
  await p.waitForSelector('#front-store:enabled');
  async function typeB(){
    await p.click('#front-save-as');await p.fill('#front-title','B');
    await p.click('#front-save-dialog .primary');
    await p.waitForSelector('#decision[open]');
    assert.match(await p.innerText('#decision'),/已有同名/);
  }
  await typeB(); await p.keyboard.press('Escape');
  assert.deepEqual(await p.evaluate(()=>writes),[]);
  await typeB();await p.evaluate(()=>revs[0]++);await confirm(p);
  await p.waitForFunction(()=>document.querySelector('#front-save').textContent.includes('刷新'));
  assert.equal(await p.evaluate(()=>plans[0].B.background),'demo.png');
  await p.click('#front-reload');await typeB();await confirm(p);
  await p.waitForFunction(()=>plans[0].B.background==='live.png');
  await p.click('#front-import');await p.waitForFunction(()=>Object.keys(plans[0]).length===2);
  assert.equal(await p.evaluate(()=>saved.background),'live.png');
  await p.click('#front-load');await confirm(p);
  await p.waitForFunction(()=>saved.background==='imported.jpg');
  assert.deepEqual(errors,[]);
});
test('theme preview, filtering and template replacement protect the active scene',async t=>{
  const {page:p,errors}=await editor(t);
  await catalog(p,'themes');
  await p.fill('#front-query','梦');
  assert.equal(await p.locator('#front-gallery button:visible').count(),1);
  await p.fill('#front-query','');
  await p.selectOption('#front-filter','widgets');
  assert.equal(await p.locator('#front-gallery button:visible').getAttribute('data-id'),'VK03-30');
  await p.selectOption('#front-filter','all');
  await p.click('[data-id="VK03-29"]');await p.keyboard.press('Escape');
  assert.equal(await p.evaluate(()=>saved.background),'live.png');
  await p.click('[data-id="VK03-29"]');await confirm(p);
  await p.waitForFunction(()=>saved.theme==='VK03-29');
  await p.click('[data-tool=templates]');await p.click('[data-layout=rings]');await confirm(p);
  await p.waitForFunction(()=>saved.widgets.length===3);
  assert.equal(await p.evaluate(()=>saved.background),null);
  await p.click('#front-undo');await p.waitForFunction(()=>saved.background==='builtin://VK03-29.gif');
  assert.deepEqual(errors,[]);
});

test('screen mode and tool navigation preserve canvas geometry and individual output state', async t=>{
  const {page:p,errors}=await editor(t);
  for (const [width,height] of [[1060,710],[900,600],[1280,800]]) {
    await p.setViewportSize({width,height});
    for(const square of [false,true]){
      await p.click(square?'#tab-cooler':'#tab-front');
      if (square && await p.isVisible('#square-studio')) await p.click('#square-studio');
      const base=await p.locator('#front-stage').boundingBox();
      if(square) assert.ok(base.width>=width*.36);
      for(const tool of ['themes','templates','library','media','layers','device']) {
        if(tool==='themes')await p.click('#front-catalog');
        await p.click('[data-tool='+tool+']');
        assert.deepEqual(await p.locator('#front-stage').boundingBox(),base);
        const overflow=await p.evaluate(()=>['body','#front-scroll','#front-page'].map(s=>{const el=document.querySelector(s);return el.scrollWidth-el.clientWidth}));
        assert.ok(Math.max(...overflow)<=1,JSON.stringify({tool,width,square,overflow}));
      }
      if(square){
        await p.click('#front-classic');
        const box=await p.locator('#lcd-screen').boundingBox();
        assert.ok(Math.abs(box.width-base.width)<1 && Math.abs(box.x-base.x)<1);
        await p.click('#classic-device-tab');
        assert.equal(await p.isVisible('#sw-swap-rb'),true);
        await p.click('#classic-themes-tab');
      }
    }
  }
  await p.click('#tab-front');await p.click('[data-tool=layers]');
  await p.click('#front-add');await p.click('[data-add="shortcut"]');
  await p.waitForFunction(()=>saved.widgets.length===2);
  assert.equal(await p.evaluate(()=>saved.widgets[1].metric),'shortcut');
  assert.equal(await p.evaluate(()=>cooler.widgets.length),1);
  assert.deepEqual(errors,[]);
});

test('drag framing previews the source crop and commits once, Escape discards a gesture',async t=>{
  const {page:p,errors}=await editor(t);
  await p.click('[data-tool=media]');
  await p.click('#front-reframe');
  await p.waitForSelector('#front-page.reframe');
  const box=await p.locator('#front-stage').boundingBox();
  const x=box.x+.45*box.width, y=box.y+.42*box.height;
  const pan=async()=>{
    await p.mouse.move(x,y);await p.mouse.down();
    await p.mouse.move(x,y+box.height*.25,{steps:4});
  };
  await pan();await p.keyboard.press('Escape');await p.mouse.up();
  assert.equal(await p.evaluate(()=>saved.view.pan_y),0);
  await pan();await p.mouse.up();await p.waitForFunction(()=>saved.view.pan_y!==0);
  assert.equal(await p.evaluate(()=>saved.view.pan_y),-30);
  assert.equal(await p.evaluate(()=>saved.view.pan_x),0);
  await p.click('#front-undo');await p.waitForFunction(()=>saved.view.pan_y===0);
  await p.click('[data-tool=layers]');
  assert.equal(await p.isVisible('#front-handles'),true);
  assert.deepEqual(errors,[]);
});

test('failed classic media selection does not leak into a subsequent brightness save',async t=>{
  const {page:p,errors}=await editor(t);
  await p.click('#tab-cooler');await p.click('#classic-themes-tab');await p.click('#dropzone');
  await p.waitForFunction(()=>document.querySelector('#sync-text').textContent.includes('媒体无法打开'));
  await p.focus('#brightness-range');await p.keyboard.press('ArrowLeft');
  await p.waitForFunction(()=>configs.length>1);
  assert.deepEqual(await p.evaluate(()=>[configs.at(-1).media_path,classic.media_kind,classic.brightness]),[null,'builtin',79]);
  assert.deepEqual(errors,[]);
});

test('app preferences and diagnostics operate separately from screen settings and report install errors in place',async t=>{
  const {page:p,errors}=await editor(t);
  await p.click('#settings');await p.click('#autostart');
  await p.waitForSelector('#autostart[aria-checked=true]');
  assert.equal(await p.isVisible('#settings-dialog'),true);
  await p.keyboard.press('Escape');
  await p.evaluate(()=>window.readings={cpu_temp_action:'install_pawnio'});
  await p.click('[data-tool=device]');await p.click('[data-diagnostics]:visible');
  await p.waitForSelector('#diagnostics-install:visible');
  assert.match(await p.innerText('#diagnostics-driver'),/就绪/);
  assert.deepEqual(await p.evaluate(()=>[installs,pawnInstalls,configs.length,login]),[0,0,0,true]);
  await p.click('#diagnostics-install');
  await p.waitForFunction(()=>document.querySelector('#diagnostics').open && document.querySelector('#diagnostics').innerText.includes('测试安装失败'));
  assert.deepEqual(await p.evaluate(()=>[installs,pawnInstalls,configs.length,login]),[0,1,0,true]);
  assert.deepEqual(errors,[]);
});

test('projection pause respects cancellation, saved output is distinguished from acknowledged frames',async t=>{
  const {page:p,errors}=await editor(t);
  assert.equal(await p.innerText('#front-revision'),'等待推送');
  await p.evaluate(()=>window.appliedRevision=window.lastRevision);
  await p.waitForFunction(()=>document.querySelector('#front-revision').textContent==='已推送');
  await p.click('#front-desktop');
  await p.waitForSelector('#front-page.desktop');
  await p.click('#front-toggle');await p.keyboard.press('Escape');
  assert.equal(await p.evaluate(()=>Boolean(extension)&&saved.enabled),true);
  await p.click('#front-toggle');await confirm(p);
  await p.waitForFunction(()=>extension===null&&!saved.enabled);
  await p.waitForFunction(()=>document.querySelector('#front-revision').textContent==='仅编辑');
  await p.click('#front-toggle');await p.waitForFunction(()=>saved.enabled);
  assert.deepEqual(await p.evaluate(()=>[extension,classic.pushing,cooler.enabled]),[null,true,true]);
  assert.deepEqual(errors,[]);
});

for (const scale of [1,1.25,1.5]) test('all widget types have an entry, only the wide panel offers touch at '+scale+'x',async t=>{
  const {page:p,errors}=await editor(t,scale);
  const touch=['shortcut','wheel','music','volume','brightness','system_keys'];
  for(const square of [false,true]){
    if(square) {await p.click('#tab-cooler');await p.click('#square-studio');await p.click('[data-tool=layers]');}
    await p.click('#front-add');
    const items=await p.locator('[data-add]').evaluateAll(buttons=>buttons.map(b=>b.dataset.add).sort());
    assert.deepEqual(items,await p.locator('#front-metric option').evaluateAll(opts=>opts.map(o=>o.value).sort()));
    assert.equal(items.length,square?34:40);
    for(const name of touch) assert.equal(items.includes(name),!square);
    await p.keyboard.press('Escape');
    await p.click('[data-tool=device]');
    assert.equal(await p.isVisible('#front-touch'),!square);
    assert.equal(await p.isVisible('#front-swap'),square);
    if(square)await p.check('#front-swap');
  }
  await p.click('#tab-front');
  assert.deepEqual(await p.evaluate(()=>[classic.swap_rb,saved.swap_rb,saved.widgets.length]),[true,undefined,1]);
  assert.deepEqual(errors,[]);
});

test('reselecting the active theme cancels a previous delayed load',async t=>{
  const {page:p,errors}=await editor(t);
  await catalog(p,'themes');
  await p.click('[data-id="VK03-29"]');await confirm(p);
  await p.waitForFunction(()=>saved.theme==='VK03-29');
  await p.evaluate(()=>window.delays={'VK03-30':450});
  await p.click('[data-id="VK03-30"]');await confirm(p);
  await p.click('[data-id="VK03-29"]');await p.waitForTimeout(550);
  assert.equal(await p.evaluate(()=>saved.theme),'VK03-29');
  assert.deepEqual(errors,[]);
});
