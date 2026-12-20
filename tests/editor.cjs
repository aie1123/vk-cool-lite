// npm run build && node --test tests/editor.cjs
// Requires Edge and playwright-core on the test machine. No hardware or Tauri process.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const { chromium } = require('playwright-core');

function fixture() {
  const cpu = {
    metric:'cpu_group', parts:['cpu_usage'], x:0, y:0, width:300, height:120,
    slots:[], fill:[0,255,255], color:[255,255,255], show_text:true, show_label:true,
    alpha:100, size:30, style:'text', font:'bold', caption:'', align:'center',
  };
  const cfg = {
    square:false, enabled:true, fps:15, color:[0,0,0], brightness:100,
    view:{fit:'cover',zoom:100,pan_x:0,pan_y:0}, widgets:[cpu],
  };
  window.classicReads = 0;
  const calculator={name:'计算器',target:'app:Microsoft.WindowsCalculator_8wekyb3d8bbwe!App',packaged:true};
  const desktop={name:'浏览器',target:'app:Browser',packaged:false};
  window.approvals=[];
  window.saved=cfg;
  window.__TAURI_INTERNALS__ = {
    metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
    transformCallback:()=>1,
    async invoke(cmd, args) {
      switch (cmd) {
        case 'get_state':
          window.classicReads++;
          return {config:{pushing:true},device:{device_name:'Cooler',connected:true},telemetry:{}};
        case 'front_status':
          return {device_name:'Front LCD',connected:true,frames:3,cfg:structuredClone(cfg)};
        case 'front_defaults': return structuredClone(cfg);
        case 'front_apply': Object.assign(cfg,structuredClone(args.cfg)); return;
        case 'front_preview': return new ArrayBuffer(960*360*4);
        case 'get_preview_frame': return new ArrayBuffer(32+480*480*2);
        case 'front_library': return {};
        case 'installed_apps': return [desktop,calculator];
        case 'installed_icon':
        case 'front_icon': return new Uint8Array(64*64*4).fill(255).buffer;
        case 'approve_installed_application':
          window.approvals.push(args.target);
          return {name:calculator.name,target:args.target};
        case 'choose_application': return {name:'本地文件',target:'C:\\Apps\\Demo.exe'};
        case 'autostart': return 'off';
        default: if (!cmd.startsWith('plugin:')) throw new Error(cmd);
      }
    },
  };
}

async function editor(t) {
  const browser = await chromium.launch({channel:'msedge'});
  t.after(()=>browser.close());
  const page = await browser.newPage({viewport:{width:1060,height:695}});
  page.setDefaultTimeout(4000);
  const errors = [];
  page.on('pageerror', e=>errors.push(e.message));
  await page.addInitScript(fixture);
  await page.route('**/*', route=>{
    const file = new URL(route.request().url()).pathname.slice(1) || 'index.html';
    if (file !== 'index.html' && !/^assets\/[\w-]+\.(js|css)$/.test(file)) return route.abort();
    return route.fulfill({path:path.join(__dirname,'..','dist',file)});
  });
  await page.goto('http://localhost/');
  await page.locator('#tab-front', {hasText:'Front LCD'}).click();
  await page.locator('[data-tool=layers]').click();
  return {page,errors};
}

test('the selected panel owns the badge and only launchers occupy binding space', async t => {
  const {page,errors}=await editor(t);
  const polls = await page.evaluate(()=>window.classicReads);
  await page.waitForFunction(count=>window.classicReads>count,polls);
  assert.equal(await page.textContent('#dev-text'),'Front LCD 已连接');
  for (const kind of ['cpu_group','wheel','gpu_group','shortcut','network_group','cpu_group']) {
    await page.selectOption('#front-metric',kind);
    const app = kind==='wheel'||kind==='shortcut';
    const box = await page.locator('#front-bindings').boundingBox();
    assert.equal(Boolean(box?.height),app,kind+' binding panel');
    assert.equal(await page.isVisible('#front-order'),kind==='wheel',kind+' wheel commands');
    if (kind==='wheel') await page.click('#front-expand');
    else assert.equal(await page.locator('#front-page.expanded').count(),0);
  }
  assert.deepEqual(errors,[]);
});

test('installed app search and file binding work independently on a shortcut and a wheel slot', async t => {
  const {page,errors}=await editor(t);
  const title='app:Microsoft.WindowsCalculator_8wekyb3d8bbwe!App';
  for (const kind of ['shortcut','wheel']) {
    const slot=kind==='wheel'?2:0;
    await page.selectOption('#front-metric',kind);
    await page.locator('#front-slot button').nth(slot).click();
    await page.click('#front-bind');
    await page.waitForFunction(i=>saved.widgets[0].slots[i]?.name==='本地文件',slot);
    await page.click('#front-installed');
    await page.getByRole('button',{name:'商店应用',exact:true}).click();
    await page.locator('#app-list canvas').first().waitFor();
    assert.equal(await page.locator('#app-list button').count(),1);
    await page.fill('#app-query','无匹配结果');
    assert.equal(await page.locator('#app-list button').count(),0);
    await page.fill('#app-query','calculator');
    await page.locator('#app-list button',{hasText:'计算器'}).click();
    await page.keyboard.press('Escape');
    assert.equal(await page.inputValue('#front-alias'),'本地文件');
    assert.equal(await page.evaluate(()=>approvals.length),kind==='wheel'?1:0);
    await page.click('#front-installed');
    await page.fill('#app-query','计算');
    await page.locator('#app-list button',{hasText:'计算器'}).click();
    await page.click('#app-confirm');
    await page.waitForFunction(({i,id})=>saved.widgets[0].slots[i]?.target===id,{i:slot,id:title});
    assert.equal(await page.inputValue('#front-alias'),'计算器');
    assert.equal(await page.locator('#front-slot canvas').count(),1);
    if(slot) assert.equal(await page.evaluate(()=>saved.widgets[0].slots[0].target),null);
  }
  assert.deepEqual(await page.evaluate(()=>approvals),[title,title]);
  assert.deepEqual(errors,[]);
});
