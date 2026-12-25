// Edge with two independent simulated LCDs. No hardware access or application launches.
const {test, before, after} = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const {chromium} = require('playwright-core');
const {fixture} = require('./browser.cjs');

const dist = process.env.VKLITE_TEST_DIST || path.resolve(__dirname, '../dist');
let browser;
before(async () => { browser = await chromium.launch({channel:'msedge'}); });
after(async () => { await browser?.close(); });

function simulatedDevices() {
  const text = (caption,x,y) => ({
    caption,x,y,metric:'text',width:128,height:46,size:30,
    slots:[],fill:[0,255,255],color:[255,255,255],show_text:true,show_label:true,
    alpha:100,panel:40,style:'text',font:'bold',align:'center',unit:'auto',
  });
  window.displays = [saved,cooler];
  for (const display of displays) display.widgets = [text('CPU',25,24),text('GPU',245,110)];
  window.edits = 0;
  const api = window.__TAURI_INTERNALS__;
  const invoke = api.invoke.bind(api);
  api.invoke = async (cmd,args = {}) => {
      switch (cmd) {
        case 'get_preview_frame': {
          const frame = new Uint16Array(16+480*480);
          const groups = args.draft.classic_builtin;
          frame.set([...(groups?.cpu?.position || [30,40]),120,48,
            ...(groups?.gpu?.position || [280,40]),120,48,70,280,130,60,380,340,80,80]);
          return frame.buffer;
        }
        case 'front_status': {
          const snapshot = await invoke(cmd,args);
          if (window.delayRead) {
            window.delayRead = false;
            await new Promise(resolve => { window.finishRead = resolve; });
          }
          return snapshot;
        }
        case 'front_apply':
          if (window.rejectOnce) {
            window.rejectOnce = false;
            window.delayRead = true;
            throw new Error('写入测试失败');
          }
          window.edits++;
          return invoke(cmd,args);
        case 'builtin_themes': return Array.from({length:args.square?32:3},(_,i)=>({
          id:(args.square?'A005-':'VK03-')+i,name:'主题 '+i,animated:i%3===0,
        }));
        default: return invoke(cmd,args);
      }
  };
}

async function editor(t) {
  const page = await browser.newPage({viewport:{width:1060,height:710},deviceScaleFactor:1.25});
  const errors = [];
  t.after(async () => { await page.close(); assert.deepEqual(errors,[]); });
  page.on('pageerror', e => errors.push(e.message));
  page.setDefaultTimeout(3500);
  await page.addInitScript({content:'('+fixture+')();('+simulatedDevices+')();'});
  await page.route('**/*', route => {
    const file = new URL(route.request().url()).pathname.slice(1) || 'index.html';
    if (file!=='index.html' && !/^assets\/[\w-]+\.(js|css)$/.test(file)) return route.abort();
    return route.fulfill({path:path.join(dist,file)});
  });
  await page.goto('http://localhost/');
  await page.locator('#tab-front',{hasText:'Front LCD'}).click();
  await page.click('[data-tool=layers]');
  return page;
}

test('classic fields commit to their original group before a pointer selects another', async t => {
  const p = await editor(t);
  await p.click('#tab-cooler');
  await p.click('[data-classic=cpu]');
  await p.fill('#classic-x','184');
  await p.click('[data-classic=gpu]');
  await p.waitForFunction(() => !!classic.classic_builtin);
  const groups = await p.evaluate(() => classic.classic_builtin);
  assert.deepEqual(groups.cpu.position,[184,40]);
  assert.equal(groups.gpu.position,null);
  assert.equal(await p.inputValue('#classic-x'),'280');
});

test('a direct field-to-handle click cannot lose edits, strand capture or block switching', async t => {
  const p = await editor(t);
  const handles = p.locator('#front-handles button');
  for (const [key, value] of [['x',184],['size',62],['caption','自定义 CPU']]) {
    if (key==='size' && !await p.isVisible('#front-size')) await p.click('#front-appearance');
    await p.fill('#front-'+key,String(value));
    await handles.nth(1).click();
    assert.equal(await p.inputValue('#front-select'),'1');
    assert.equal(await p.evaluate(k => displays[0].widgets[0][k],key),value);
    assert.equal(await p.inputValue('#front-caption'),'GPU');
    await handles.nth(0).click();
  }
  const b = await handles.nth(1).boundingBox();
  await p.mouse.move(b.x+40,b.y+10);
  await p.mouse.down();
  await p.mouse.move(b.x+110,b.y+40,{steps:4});
  await p.mouse.up();
  assert.ok(await p.evaluate(() => displays[0].widgets[1].x>300));
  assert.equal(await p.evaluate(() => edits),4);
  await p.click('#tab-cooler');
  await p.waitForSelector('[data-classic=cpu]');
});

test('focused layer owns nudge and Delete, including after undo, redo and reordering', async t => {
  const p = await editor(t);
  const controls = p.locator('#front-handles button');
  await controls.first().focus();
  await p.keyboard.press('Tab');
  await p.keyboard.press('Enter');
  await p.keyboard.press('ArrowRight');
  const coords = () => p.evaluate(() => displays[0].widgets.map(w=>w.x));
  assert.deepEqual(await coords(),[25,246]);
  await p.keyboard.press('Control+z');
  assert.deepEqual(await coords(),[25,245]);
  assert.equal(await p.inputValue('#front-select'),'1');
  assert.equal(await p.locator('#front-handles :focus').getAttribute('title'),'GPU');
  await p.keyboard.press('Control+y');
  await p.click('#front-down');
  assert.deepEqual(await coords(),[246,25]);
  await p.click('#front-undo');
  await p.keyboard.press('Shift+ArrowRight');
  assert.deepEqual(await coords(),[25,256]);
  await p.keyboard.press('Delete');
  assert.deepEqual(await coords(),[25]);
  await p.keyboard.press('Control+z');
  assert.deepEqual(await coords(),[25,256]);
  assert.equal(await p.inputValue('#front-select'),'1');
  await p.fill('#front-caption','新名称');
  await p.keyboard.press('Delete');
  assert.deepEqual(await coords(),[25,256]);
});

test('Esc, focus loss and pointer cancellation roll back each editor without saving', async t => {
  const p = await editor(t);
  async function moveAndCancel(selector, kind) {
    const b = await p.locator(selector).boundingBox();
    await p.mouse.move(b.x+12,b.y+12);
    await p.mouse.down();
    await p.mouse.move(b.x+82,b.y+54,{steps:4});
    if (kind==='Escape') await p.keyboard.press('Escape');
    else if (kind==='blur') await p.evaluate(() => window.dispatchEvent(new Event('blur')));
    else await p.dispatchEvent(selector,'pointercancel',{pointerId:1});
    await p.mouse.up();
  }
  for (const kind of ['Escape','blur','cancel']) {
    await moveAndCancel('#front-handles button[title=GPU]',kind);
    assert.equal(await p.inputValue('#front-x'),'245');
    assert.equal(await p.evaluate(() => edits),0);
  }
  await p.click('#tab-cooler');
  await p.waitForSelector('[data-classic=gpu]');
  for (const kind of ['Escape','blur','cancel']) {
    await moveAndCancel('[data-classic=gpu]',kind);
    await p.waitForFunction(() => document.querySelector('#classic-x').value==='280');
    assert.equal(await p.evaluate(() => classic.classic_builtin),undefined);
  }
  await p.keyboard.press('ArrowRight');
  await p.waitForFunction(() => classic.classic_builtin?.gpu.position?.[0]===281);
});

test('a delayed read after failure never overwrites a newer draft or next save', async t => {
  const p = await editor(t);
  await p.evaluate(() => window.rejectOnce = true);
  await p.fill('#front-x','92');
  await p.keyboard.press('Tab');
  await p.waitForFunction(() => !!window.finishRead);
  assert.match(await p.textContent('#front-save'),/写入测试失败/);
  await p.fill('#front-x','184');
  await p.keyboard.press('Tab');
  await p.evaluate(() => finishRead());
  await p.waitForFunction(() => displays[0].widgets[0].x===184);
  assert.equal(await p.inputValue('#front-x'),'184');
  await p.fill('#front-y','72');
  await p.keyboard.press('Tab');
  await p.waitForFunction(() => displays[0].widgets[0].y===72);
  assert.equal(await p.evaluate(() => displays[0].widgets[0].x),184);
});

test('switching devices restores each tool, layer, wheel slot and independent history', async t => {
  const p = await editor(t);
  await p.selectOption('#front-select','1');
  await p.selectOption('#front-metric','wheel');
  await p.locator('#front-slot button').nth(3).click();
  await p.fill('#front-alias','音乐');
  await p.keyboard.press('Tab');
  await p.click('#tab-cooler');
  await p.click('#square-studio');
  await p.click('[data-tool=layers]');
  await p.fill('#front-x','74');
  await p.keyboard.press('Tab');
  await p.click('[data-tool=device]');
  await p.click('#tab-front');
  assert.equal(await p.isVisible('#front-layers'),true);
  assert.equal(await p.inputValue('#front-select'),'1');
  assert.equal(await p.inputValue('#front-alias'),'音乐');
  await p.click('#front-undo');
  assert.equal(await p.inputValue('#front-alias'),'应用 4');
  await p.click('#tab-cooler');
  assert.equal(await p.isVisible('#front-device'),true);
  await p.click('[data-tool=layers]');
  assert.equal(await p.inputValue('#front-select'),'0');
  assert.equal(await p.inputValue('#front-x'),'74');
  await p.click('#front-undo');
  assert.equal(await p.inputValue('#front-x'),'25');
  await p.click('#tab-front');
  await p.click('#front-redo');
  assert.equal(await p.inputValue('#front-alias'),'音乐');
});

test('classic history keeps CPU and GPU edits separate and moves focus back to the edited group', async t => {
  const p = await editor(t);
  await p.click('#tab-cooler');
  await p.click('[data-classic=cpu]');
  await p.keyboard.press('ArrowRight');
  await p.waitForFunction(() => classic.classic_builtin.cpu.position[0]===31);
  await p.click('[data-classic=gpu]');
  await p.keyboard.press('Control+z');
  await p.waitForFunction(() => classic.classic_builtin.cpu.position===null);
  assert.equal(await p.getAttribute(':focus','data-classic'),'cpu');
  await p.click('#classic-redo');
  await p.waitForFunction(() => classic.classic_builtin.cpu.position?.[0]===31);
  assert.equal(await p.getAttribute(':focus','data-classic'),'cpu');
  await p.keyboard.press('Shift+ArrowRight');
  await p.waitForFunction(() => classic.classic_builtin.cpu.position?.[0]===41);
  assert.equal(await p.evaluate(() => classic.classic_builtin.gpu.position),null);
});

test('classic device, inspector and theme tools stay mutually exclusive', async t => {
  const p = await editor(t);
  await p.click('#tab-cooler');
  await p.click('#classic-device-tab');
  assert.equal(await p.isVisible('#classic-device'),true);
  assert.equal(await p.isVisible('.telemetry-card'),false);
  await p.click('[data-classic=gpu]');
  assert.equal(await p.isVisible('#classic-device'),false);
  assert.equal(await p.isVisible('#classic-inspector'),true);
  assert.equal(await p.isVisible('.telemetry-card'),true);
  await p.click('#classic-themes-tab');
  assert.equal(await p.isVisible('#classic-themes'),true);
  assert.equal(await p.isVisible('#classic-inspector'),false);
  await p.click('#classic-edit');
  assert.equal(await p.getAttribute('[data-choose=gpu]','aria-pressed'),'true');
});

test('keyboard actions target the focused handle even without a preceding click', async t => {
  const p = await editor(t);
  await p.locator('#front-handles button').first().focus();
  await p.keyboard.press('Tab');
  await p.keyboard.press('Shift+ArrowRight');
  assert.deepEqual(await p.evaluate(() => displays[0].widgets.map(w=>w.x)),[25,255]);
  await p.keyboard.press('Shift+Tab');
  await p.keyboard.press('Delete');
  assert.deepEqual(await p.evaluate(() => displays[0].widgets.map(w=>w.caption)),['GPU']);
});

test('renaming a wheel slot then clicking a different one preserves both identities', async t => {
  const p = await editor(t);
  await p.selectOption('#front-metric','wheel');
  const slots = p.locator('#front-slot button');
  await slots.nth(3).click();
  await p.fill('#front-alias','音乐');
  await slots.nth(2).click();
  assert.equal(await p.inputValue('#front-alias'),'应用 3');
  assert.equal(await p.evaluate(() => displays[0].widgets[0].slots[3].name),'音乐');
  await p.click('#front-undo');
  assert.equal(await p.inputValue('#front-alias'),'应用 4');
  await p.click('#front-redo');
  assert.equal(await p.evaluate(() => displays[0].widgets[0].slots[3].name),'音乐');
  assert.equal(await p.inputValue('#front-alias'),'音乐');
});

test('gallery search, list scroll and classic group selection survive mode and screen switches', async t => {
  const p = await editor(t);
  await p.click('#tab-cooler');
  await p.click('[data-classic=gpu]');
  await p.click('#square-studio');
  await p.click('#front-catalog');
  await p.waitForSelector('#front-gallery button:visible');
  await p.fill('#front-query','主题');
  await p.selectOption('#front-filter','static');
  const list = p.locator('#front-gallery');
  const scrollTop = await list.evaluate(el => { el.scrollTop=93; return el.scrollTop; });
  assert.ok(scrollTop>0);
  await p.click('[data-tool=layers]');
  await p.click('#front-catalog');
  assert.equal(await list.evaluate(el=>el.scrollTop),scrollTop);
  await p.click('#tab-front');
  await p.click('#tab-cooler');
  await p.waitForSelector('#front-gallery button:visible');
  assert.equal(await p.inputValue('#front-query'),'主题');
  assert.equal(await p.inputValue('#front-filter'),'static');
  assert.equal(await list.evaluate(el=>el.scrollTop),scrollTop);
  await p.click('#front-classic');
  assert.equal(await p.isVisible('#classic-inspector'),true);
  assert.equal(await p.getAttribute('[data-choose=gpu]','aria-pressed'),'true');
});

test('the 27th layer of Dream stays selected through resizing and undo without firing an application', async t => {
  const p = await editor(t);
  const {widgets} = require('../src-tauri/resources/themes/VK03-29.json');
  await p.click('#tab-cooler');
  await p.evaluate(rows => { saved.widgets=rows; },widgets);
  await p.click('#tab-front');
  const shortcut = p.locator('#front-handles button').nth(26);
  await shortcut.click();
  assert.equal(await p.inputValue('#front-select'),'26');
  assert.equal(await p.inputValue('#front-metric'),'shortcut');
  const grip = await shortcut.locator('i').boundingBox();
  await p.mouse.move(grip.x+5,grip.y+5);
  await p.mouse.down();
  await p.mouse.move(grip.x+25,grip.y+22,{steps:5});
  assert.equal(await p.evaluate(() => edits),0);
  await p.mouse.up();
  const widened = await p.evaluate(() => saved.widgets[26].width);
  assert.ok(widened>widgets[26].width);
  assert.equal(await p.evaluate(() => edits),1);
  await p.keyboard.press('Control+z');
  assert.equal(await p.inputValue('#front-select'),'26');
  assert.equal(await p.evaluate(() => saved.widgets[26].width),widgets[26].width);
  await p.keyboard.press('Control+Shift+z');
  assert.equal(await p.evaluate(() => saved.widgets[26].width),widened);
  assert.deepEqual(await p.evaluate(() => saved.widgets[25]),widgets[25]);
  assert.deepEqual(await p.evaluate(() => approvals),[]);
});

test('recovery preserves an uncommitted focused input and rolls back an invalid completed change', async t => {
  const p = await editor(t);
  const failX = async () => {
    await p.evaluate(() => { window.finishRead = null; window.rejectOnce = true; });
    await p.fill('#front-x','90');
    await p.keyboard.press('Tab');
    await p.waitForFunction(() => !!window.finishRead);
  };
  await failX();
  await p.evaluate(() => finishRead());
  await p.waitForFunction(() => document.querySelector('#front-x').value==='25');
  assert.match(await p.textContent('#front-save'),/未保存/);
  assert.equal(await p.isDisabled('#front-undo'),true,'a rejected edit is not an undo step');
  await failX();
  await p.fill('#front-x','184');
  await p.evaluate(() => finishRead());
  assert.equal(await p.inputValue('#front-x'),'184');
  await p.keyboard.press('Tab');
  await p.waitForFunction(() => displays[0].widgets[0].x===184);
  assert.equal(await p.evaluate(() => edits),1);
  await p.click('#front-undo');
  assert.equal(await p.inputValue('#front-x'),'25','undo restores the last accepted value');
});

test('cancelling a drag during failure recovery restores the accepted layout and history', async t => {
  const p = await editor(t);
  await p.evaluate(() => window.rejectOnce = true);
  await p.fill('#front-x','90');
  await p.keyboard.press('Tab');
  await p.waitForFunction(() => !!window.finishRead);
  const handle = p.locator('#front-handles button').first();
  const b = await handle.boundingBox();
  await p.mouse.move(b.x+12,b.y+12);
  await p.mouse.down();
  await p.mouse.move(b.x+78,b.y+12);
  await p.evaluate(() => finishRead());
  await p.keyboard.press('Escape');
  await p.mouse.up();
  assert.equal(await p.inputValue('#front-x'),'25');
  assert.equal(await p.isDisabled('#front-undo'),true);
  assert.equal(await p.evaluate(() => edits),0);
});

test('per-panel appearance expansion follows the selected layer across device switches', async t => {
  const p = await editor(t);
  await p.click('#front-appearance');
  assert.equal(await p.isVisible('#front-size'),true);
  await p.click('#tab-cooler');
  await p.click('#square-studio');
  await p.click('[data-tool=layers]');
  assert.equal(await p.isVisible('#front-size'),false);
  await p.click('#tab-front');
  assert.equal(await p.isVisible('#front-size'),true);
});

test('a Win+P transition during an edit cancels the unfinished movement', async t => {
  const p = await editor(t);
  const handle = p.locator('#front-handles button').first();
  const b = await handle.boundingBox();
  await p.mouse.move(b.x+12,b.y+12);
  await p.mouse.down();
  await p.mouse.move(b.x+72,b.y+32);
  await p.evaluate(() => { window.extension = '960×360 · X 2560  Y 0'; });
  await p.waitForSelector('#front-desktop-panel:visible');
  await p.mouse.up();
  assert.equal(await p.evaluate(() => edits),0);
  await p.evaluate(() => { window.waiting=true; });
  await p.waitForSelector('#front-layers:visible');
  assert.equal(await p.inputValue('#front-x'),'25');
});

test('classic dragging the just edited group starts from the committed coordinates', async t => {
  const p = await editor(t);
  await p.click('#tab-cooler');
  await p.click('[data-classic=cpu]');
  await p.fill('#classic-x','184');
  const box = await p.locator('[data-classic=cpu]').boundingBox();
  const width = (await p.locator('#classic-handles').boundingBox()).width;
  await p.mouse.move(box.x+15,box.y+15);
  await p.mouse.down();
  await p.mouse.move(box.x+15+width/10,box.y+15,{steps:4});
  await p.mouse.up();
  await p.waitForFunction(() => classic.classic_builtin?.cpu.position?.[0]!==184 && classic.classic_builtin?.cpu.position);
  const x = await p.evaluate(() => classic.classic_builtin.cpu.position[0]);
  assert.ok(Math.abs(x-232)<2,'expected 184 + 48 instead of 30 + 48, got '+x);
});

test('an interrupted classic opacity gesture cannot lock other groups or apply its draft', async t => {
  const p = await editor(t);
  await p.click('#tab-cooler');
  await p.click('[data-classic=cpu]');
  const slider = p.locator('#classic-alpha');
  const b = await slider.boundingBox();
  await p.mouse.move(b.x+b.width-5,b.y+b.height/2);
  await p.mouse.down();
  await p.mouse.move(b.x+b.width/3,b.y+b.height/2,{steps:3});
  assert.ok(+(await slider.inputValue())<50);
  await p.keyboard.press('Escape');
  await p.mouse.up();
  await p.click('[data-classic=gpu]');
  assert.equal(await p.inputValue('#classic-x'),'280');
  await p.click('[data-classic=cpu]');
  assert.equal(await slider.inputValue(),'100');
  assert.equal(await p.isDisabled('#classic-undo'),true);
});
