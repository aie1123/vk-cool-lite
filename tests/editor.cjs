// npm run build && node --test tests/editor.cjs
// Requires Edge and playwright-core on the test machine. No hardware or Tauri process.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const {editor} = require('./browser.cjs');

test('widget motion keeps its own PNG or video and does not disable the next theme',async t=>{
  const {page,errors}=await editor(t);
  await page.click('#front-catalog');
  await page.getByRole('button',{name:'落英'}).click();
  await page.click('#decision-ok');
  await page.waitForFunction(()=>saved.background==='builtin://VK03-30.png');
  assert.equal(await page.isChecked('#front-motion'),true);
  assert.equal(await page.innerText('[data-id="VK03-30"] small'),'控件动效');
  await page.uncheck('#front-motion');
  await page.waitForFunction(()=>saved.theme_motion===false);
  assert.equal(await page.evaluate(()=>saved.background),'builtin://VK03-30.png');
  await page.click('[data-tool=media]');
  await page.click('#front-image');
  await page.waitForFunction(()=>saved.background?.endsWith('cat.mp4'));
  await page.click('#front-catalog');
  await page.check('#front-motion');
  await page.waitForFunction(()=>saved.theme_motion===true);
  assert.match(await page.evaluate(()=>saved.background),/cat\.mp4$/);
  await page.uncheck('#front-motion');
  await page.getByRole('button',{name:'梦境'}).click();
  await page.click('#decision-ok');
  await page.waitForFunction(()=>saved.background==='builtin://VK03-29.gif');
  await page.click('#tab-cooler');
  await page.click('#square-studio');
  await page.click('#front-catalog');
  await page.getByRole('button',{name:'方屏示例'}).click();
  await page.click('#decision-ok');
  await page.waitForFunction(()=>cooler.theme==='A005-01');
  assert.equal(await page.evaluate(()=>saved.theme),'VK03-29');
  assert.equal(await page.isDisabled('#front-motion'),true);
  assert.equal(await page.isChecked('#front-motion'),false);
  assert.deepEqual(errors,[]);
});

test('the last selected theme wins while the previous request is still pending',async t=>{
  const {page,errors}=await editor(t);
  await page.click('#front-catalog');
  await page.evaluate(()=>{
    window.delays={'VK03-29':650,'VK03-30':100};
  });
  await page.click('[data-id="VK03-29"]');
  await page.click('#decision-ok');
  await page.click('[data-id="VK03-30"]');
  await page.click('#decision-ok');
  await page.waitForFunction(()=>saved.background?.includes('VK03-30'));
  await page.waitForTimeout(680);
  assert.equal(await page.evaluate(()=>saved.theme),'VK03-30');
  assert.deepEqual(errors,[]);
});

test('built-in themes preserve device switches, allow still mode and undo without importing',async t=>{
  const {page,errors}=await editor(t);
  await page.click('#front-catalog');
  await page.getByRole('button',{name:'梦境'}).click();
  await page.click('#decision-ok');
  await page.waitForFunction(()=>saved.background==='builtin://VK03-29.gif');
  assert.equal(await page.evaluate(()=>saved.enabled),true);
  await page.uncheck('#front-motion');
  await page.waitForFunction(()=>saved.background==='builtin://VK03-29.png');
  await page.click('[data-tool=layers]');
  assert.equal(await page.inputValue('#front-style'),'needle');
  assert.equal(await page.inputValue('#front-unit'),'MHz');
  await page.selectOption('#front-style','segments');
  await page.selectOption('#front-unit','GHz');
  await page.waitForFunction(()=>saved.widgets[0].unit==='GHz');
  await page.click('#front-undo');
  await page.waitForFunction(()=>saved.widgets[0].unit==='MHz');
  assert.equal(await page.evaluate(()=>saved.widgets[0].style),'segments');
  await page.click('#tab-cooler');
  await page.click('#square-studio');
  await page.click('#front-catalog');
  await page.getByRole('button',{name:'方屏示例'}).waitFor();
  assert.equal(await page.getByRole('button',{name:'梦境'}).count(),0);
  assert.deepEqual(errors,[]);
});

test('reselecting a theme preserves custom shortcuts and video until an explicit reset, which can be undone',async t=>{
  const {page,errors}=await editor(t);
  const themes=page.locator('#front-catalog');
  const card=page.getByRole('button',{name:'落英',exact:true});
  await themes.click();
  await card.click();
  await page.click('#decision-ok');
  await page.waitForFunction(()=>saved.theme==='VK03-30');
  await page.click('[data-tool=layers]');
  await page.selectOption('#front-metric','shortcut');
  await page.click('#front-bind');
  await page.click('[data-tool=media]');
  await page.click('#front-image');
  await page.waitForFunction(()=>saved.background?.endsWith('cat.mp4'));
  const custom=await page.evaluate(()=>saved);
  assert.ok(custom.widgets[0].slots[0].target);
  await themes.click();
  await card.click();
  await page.click('[data-tool=layers]');
  assert.equal(await page.inputValue('#front-metric'),'shortcut');
  assert.deepEqual(await page.evaluate(()=>saved),custom);
  await themes.click();
  await page.getByRole('button',{name:'恢复主题默认'}).click();
  await page.click('#decision-ok');
  await page.waitForFunction(()=>saved.widgets[0].metric==='cpu_freq');
  assert.match(await page.evaluate(()=>saved.background),/^builtin:\/\/VK03-30\./);
  await page.click('#front-undo');
  await page.waitForFunction(()=>saved.background?.endsWith('cat.mp4'));
  assert.deepEqual(await page.evaluate(()=>saved),custom);
  assert.deepEqual(errors,[]);
});

test('a local video keeps theme frames, independent opacity, motion safety and undo',async t=>{
  const {page,errors}=await editor(t);
  await page.click('#front-catalog');
  await page.getByRole('button',{name:'梦境'}).click();
  await page.click('#decision-ok');
  await page.waitForFunction(()=>saved.background==='builtin://VK03-29.gif');
  await page.click('[data-tool=media]');
  await page.click('#front-image');
  await page.waitForFunction(()=>saved.background?.endsWith('cat.mp4'));
  assert.equal(await page.innerText('#front-name'),'cat.mp4');
  assert.equal(await page.isVisible('#front-frame-opacity'),true);
  assert.match(await page.innerText('#front-frame-name'),/梦境/);
  await page.fill('#front-frame-opacity','60');
  await page.press('#front-frame-opacity','Tab');
  await page.waitForFunction(()=>saved.frame_opacity===60);
  await page.click('#front-catalog');
  assert.equal(await page.getAttribute('[data-id="VK03-29"]','aria-pressed'),'true');
  assert.equal(await page.isDisabled('#front-motion'),true);
  await page.dispatchEvent('#front-motion','change');
  await page.click('[data-tool=media]');
  await page.check('#front-only');
  assert.equal(await page.isDisabled('#front-frame-opacity'),true);
  await page.uncheck('#front-only');
  await page.click('#front-clear');
  await page.waitForFunction(()=>saved.background===null);
  assert.equal(await page.inputValue('#front-frame-opacity'),'60');
  await page.click('#front-undo');
  await page.waitForFunction(()=>saved.background?.endsWith('cat.mp4'));
  assert.equal(await page.evaluate(()=>saved.theme),'VK03-29');
  await page.click('[data-tool=layers]');
  await page.click('#front-reset');
  await page.click('#decision-ok');
  await page.waitForFunction(()=>!saved.theme);
  await page.click('[data-tool=media]');
  assert.equal(await page.isVisible('#front-frame-opacity'),false);
  assert.equal(await page.innerText('#front-name'),'cat.mp4');
  assert.deepEqual(errors,[]);
});

test('classic CPU and GPU frequencies keep their units when readings go missing',async t=>{
  const {page,errors}=await editor(t);
  await page.evaluate(()=>window.readings={cpu_freq_ghz:5.58,gpu_freq_mhz:2640});
  await page.click('#tab-cooler');
  const cpu=page.locator('#val-cpu-freq');
  const gpu=page.locator('#val-gpu-freq');
  await page.waitForSelector('#val-cpu-freq:not(.muted)');
  assert.equal(await cpu.innerText(),'5.58 GHz');
  assert.equal(await gpu.innerText(),'2640 MHz');
  await page.evaluate(()=>window.readings={cpu_freq_ghz:null,gpu_freq_mhz:null});
  await page.waitForSelector('#val-gpu-freq.muted');
  assert.equal(await cpu.innerText(),'-- GHz');
  assert.equal(await gpu.innerText(),'-- MHz');
  assert.deepEqual(errors,[]);
});

test('widget range and desktop frame limit save and restore independently',async t=>{
  const {page,errors}=await editor(t);
  await page.selectOption('#front-metric','cpu_freq');
  await page.selectOption('#front-style','bar');
  const range=page.getByRole('spinbutton',{name:'量程'});
  assert.equal(await range.inputValue(),'6000');
  await range.fill('5250');
  await range.press('Tab');
  await page.waitForFunction(()=>saved.widgets[0].limit===5250);
  await page.click('#front-desktop');
  const rate=page.getByRole('combobox',{name:'推屏帧率上限'});
  assert.equal(await rate.inputValue(),'30');
  await rate.selectOption('24');
  await page.waitForFunction(()=>options.fps===24);
  await page.getByRole('button',{name:'断开副屏并恢复监控'}).click();
  await page.click('#decision-ok');
  await page.click('#tab-cooler');
  await page.click('#tab-front');
  await page.click('[data-tool=layers]');
  assert.equal(await range.inputValue(),'5250');
  await page.click('#front-desktop');
  assert.equal(await rate.inputValue(),'24');
  assert.deepEqual(errors,[]);
});

test('MCVKC03 offers both reading directions and remembers sizes independently',async t=>{
  const {page,errors}=await editor(t);
  await page.click('#front-desktop');
  await page.waitForSelector('#front-desktop-panel:visible');
  const angle=page.getByRole('combobox',{name:'方向',exact:true});
  const size=page.getByRole('combobox',{name:'分辨率',exact:true});
  assert.equal(await angle.count(),1);
  assert.deepEqual(await angle.locator('option').evaluateAll(nodes=>nodes.map(n=>Number(n.value))),[0,90,180,270]);
  const sizes=()=>size.locator('option').evaluateAll(nodes=>nodes.map(n=>n.textContent.match(/\d+×\d+/)[0]));
  assert.deepEqual(await sizes(),['960×360','1280×480','1440×540','1600×600','1728×648','1920×720']);
  await size.selectOption('1600');
  await angle.selectOption('90');
  await page.waitForFunction(()=>document.querySelector('#front-space').value==='1440');
  assert.deepEqual(await sizes(),['360×960','480×1280','540×1440','600×1600','648×1728','720×1920']);
  await size.selectOption('1280');
  await angle.selectOption('270');
  await page.waitForFunction(()=>window.options.angle===270);
  assert.equal(await size.inputValue(),'1280');
  await page.evaluate(()=>window.waiting=true);
  await page.waitForSelector('#front-desktop-waiting:visible');
  await page.evaluate(()=>window.waiting=false);
  await page.waitForSelector('#front-desktop-panel:visible');
  assert.equal(await angle.inputValue(),'270');
  assert.equal(await size.inputValue(),'1280');
  await angle.selectOption('180');
  await page.waitForFunction(()=>window.options.angle===180);
  assert.equal(await size.inputValue(),'1600');
  await angle.selectOption('90');
  await page.waitForFunction(()=>window.options.angle===90);
  assert.equal(await size.inputValue(),'1280');
  await page.click('#front-landscape');
  await page.waitForFunction(()=>window.options.angle===0);
  assert.equal(await size.inputValue(),'1600');
  assert.deepEqual(errors,[]);
});

test('first-use consent, desktop size, rate, touch calibration and Win+P transitions',async t=>{
  const {page,errors}=await editor(t);
  await page.evaluate(()=>window.driver='missing');
  await page.click('#front-desktop');
  await page.click('#front-driver-cancel');
  assert.equal(await page.evaluate(()=>window.installs),0);
  await page.click('#front-desktop');
  await page.click('#front-driver-install');
  await page.waitForSelector('#front-desktop-panel:visible');
  assert.equal(await page.evaluate(()=>window.installs),1);
  await page.getByRole('combobox',{name:'分辨率',exact:true}).selectOption('1920');
  await page.getByRole('combobox',{name:'推屏帧率上限',exact:true}).selectOption('24');
  await page.waitForFunction(()=>window.options.landscape===1920 && window.options.fps===24);
  await page.click('#front-desktop-touch');
  await page.waitForFunction(()=>window.desktopTouch==='calibrating');
  await page.waitForSelector('#front-angle:disabled');
  assert.equal(await page.isDisabled('#front-space'),true);
  await page.evaluate(()=>window.waiting=true);
  await page.waitForSelector('#front-desktop-waiting:visible');
  assert.equal(await page.isVisible('[data-tool=layers]'),true);
  await page.evaluate(()=>window.waiting=false);
  await page.waitForSelector('#front-desktop-panel:visible');
  assert.equal(await page.evaluate(()=>window.installs),1);
  assert.deepEqual(errors,[]);
});

test('only MCVKC03 offers a temporary desktop and returns to the unchanged monitor layout', async t => {
  const {page,errors} = await editor(t);
  const layout = await page.evaluate(()=>window.saved);
  await page.getByRole('button',{name:'扩展桌面', exact:true}).click();
  await page.waitForSelector('#front-desktop-panel:visible');
  assert.match(await page.innerText('#front-desktop-panel'),/960×360/);
  assert.equal(await page.isVisible('#front-handles'),false);
  assert.equal(await page.isVisible('[data-tool=layers]'),false);
  await page.click('#tab-cooler');
  await page.click('#square-studio');
  await page.waitForSelector('#front-page.square:visible');
  assert.equal(await page.isVisible('#front-desktop'),false);
  assert.equal(await page.isVisible('#front-desktop-panel'),false);
  await page.click('#tab-front');
  await page.getByRole('button',{name:'断开副屏并恢复监控',exact:true}).click();
  await page.click('#decision-ok');
  await page.waitForSelector('#front-handles:visible');
  assert.equal(await page.isVisible('[data-tool=layers]'),true);
  assert.deepEqual(await page.evaluate(()=>window.saved),layout);
  assert.deepEqual(errors,[]);
});

test('MSI fan picker shows the active header and preserves a pump binding when offline', async t => {
  const {page,errors}=await editor(t);
  await page.selectOption('#front-metric','cpu_fan');
  const select='select[data-source=cpu_fan]';
  const pump='pawn:ms7e49:PUMP_SYS1';
  await page.evaluate(()=>{
    const rpms={CPU_FAN1:1240,PUMP_SYS1:2494,SYS_FAN1:0,SYS_FAN2:1026,SYS_FAN3:1105,SYS_FAN4:0,SYS_FAN5:0};
    window.fanCatalog={
      automatic:{cpu_fan:'1240 RPM'},hwinfo:false,fan_note:null,
      choices:{cpu_fan:Object.entries(rpms).map(([header,n])=>({
        id:'pawn:ms7e49:'+header,name:'MSI · '+header,text:n+' RPM',unit:'rpm',
      }))},
    };
    window.sensorCatalog={automatic:{cpu_fan:'—'},choices:{cpu_fan:[]},hwinfo:false,fan_note:'正在读取主板风扇'};
  });
  await page.click('#front-sources');
  assert.match(await page.textContent('#source-hint'),/正在读取主板风扇/);
  await page.focus(select);
  await page.evaluate(()=>{window.sensorCatalog=window.fanCatalog;});
  await page.waitForFunction(()=>document.querySelector('[data-source=cpu_fan]').options.length===8);
  assert.match(await page.textContent('#source-status'),/MSI 主板 · 7 路/);
  assert.doesNotMatch(await page.textContent('#source-hint'),/需要兼容|HWiNFO/);
  assert.match(await page.textContent(select+' option:checked'),/CPU_FAN1/);
  assert.match(await page.textContent(select),/SYS_FAN1\s+·\s+0 RPM/);
  await page.selectOption(select,pump);
  assert.equal(await page.textContent('#source-list output'),'2494 RPM');
  await page.click('#source-save');
  await page.waitForFunction(id=>saved.widgets[0].sources?.cpu_fan===id,pump);
  await page.evaluate(()=>{
    window.sensorCatalog={automatic:{cpu_fan:'—'},choices:{cpu_fan:[]},hwinfo:false,fan_note:'需要管理员权限访问主板风扇'};
  });
  await page.click('#front-sources');
  assert.equal(await page.inputValue(select),pump);
  assert.match(await page.textContent('#source-hint'),/管理员权限/);
  assert.equal(await page.textContent('#source-list output'),'来源离线');
  await page.click('#source-auto');
  await page.click('#source-save');
  await page.waitForFunction(()=>!saved.widgets[0].sources?.cpu_fan);
  assert.deepEqual(errors,[]);
});

test('front system keys explain the power gesture and keep the app chooser separate', async t => {
  const {page,errors}=await editor(t);
  const option=page.locator('#front-metric option[value=system_keys]');
  assert.equal(await option.count(),1);
  await page.selectOption('#front-metric','system_keys');
  await page.waitForFunction(()=>saved.widgets[0].metric==='system_keys');
  assert.match(await page.textContent('#front-system-help'),/2 秒内.*3 次/);
  assert.equal(await page.isVisible('#front-system-help'),true);
  assert.equal(await page.isVisible('#front-bindings'),false);
  await page.fill('#front-width','40');
  await page.keyboard.press('Tab');
  assert.equal(await page.inputValue('#front-width'),'200');
  await page.selectOption('#front-metric','shortcut');
  assert.equal(await page.isVisible('#front-system-help'),false);
  assert.equal(await page.isVisible('#front-installed'),true);
  assert.deepEqual(errors,[]);
});

test('preview highlights an app, cancels slide-out and selects only for editing without moving the canvas',async t=>{
  const {page,errors}=await editor(t);
  await page.click('#front-catalog');
  await page.click('[data-tool=templates]');
  await page.click('[data-layout=launchers]');
  await page.click('#decision-ok');
  await page.click('[data-tool=layers]');
  await page.selectOption('#front-select','1');
  await page.click('#front-bind');
  await page.waitForFunction(()=>saved.widgets[1].slots[0].target);
  const original=await page.evaluate(()=>saved);
  await page.selectOption('#front-select','3');
  const icon=page.locator('#front-handles button[title="本地文件"]');
  const stage=page.locator('#front-stage');
  const shade=()=>icon.evaluate(el=>getComputedStyle(el).backgroundColor);
  for (const width of [900,1060]) {
    await page.setViewportSize({width,height:width===900?600:696});
    await page.click('#front-catalog');
    const canvas=await stage.boundingBox();
    const box=await icon.boundingBox();
    const x=box.x+box.width/2, y=box.y+box.height/2;
    await page.mouse.move(x,y);
    const normal=await shade();
    await page.mouse.down();
    const pressed=await shade();
    assert.notEqual(pressed,normal);
    assert.deepEqual(await stage.boundingBox(),canvas);
    await page.mouse.move(box.x+box.width+5,y);
    assert.notEqual(await shade(),pressed);
    await page.mouse.up();
    assert.equal(await page.isVisible('#front-themes'),true);
    assert.deepEqual(await page.evaluate(()=>saved),original);
    await icon.click();
    assert.equal(await page.isVisible('#front-installed'),true);
    assert.equal(await page.inputValue('#front-alias'),'本地文件');
    assert.equal(await icon.getAttribute('aria-pressed'),'true');
    assert.match(await page.innerText('#front-gesture'),/预览不会启动程序/);
    assert.deepEqual(await stage.boundingBox(),canvas);
    assert.deepEqual(await page.evaluate(()=>saved),original);
  }
  const pos=await icon.boundingBox();
  const x=pos.x+pos.width/2, y=pos.y+pos.height/2;
  await page.mouse.move(x,y);
  await page.mouse.down();
  await page.dispatchEvent('#front-handles button[title="应用 2"]','pointercancel',{pointerId:42});
  await page.mouse.move(x+24,y+24,{steps:4});
  await page.mouse.up();
  await page.waitForFunction(()=>saved.widgets[1].x>28 && saved.widgets[1].y>124);
  assert.deepEqual(await page.evaluate(()=>saved.widgets[1].slots),original.widgets[1].slots);
  assert.deepEqual(await page.evaluate(()=>saved.widgets[2]),original.widgets[2]);
  assert.deepEqual(await page.evaluate(()=>approvals),[]);
  assert.deepEqual(errors,[]);
});

test('small windows fit theme cards and app binding before opening appearance settings',async t=>{
  const {page,errors}=await editor(t);
  for (const width of [1060,900]) {
    const height=width===900?600:696;
    await page.setViewportSize({width,height});
    await page.click('#front-catalog');
    const bottom=()=>page.locator('.front-tools').evaluate(el=>el.getBoundingClientRect().bottom);
    assert.ok(await bottom()<=height,'whole theme panel visible');
    await page.click('[data-tool=layers]');
    for (const app of ['shortcut','wheel']) {
      await page.selectOption('#front-metric',app);
      assert.ok(await bottom()<=height,'binding and position controls visible');
      const appearance=page.getByRole('button',{name:'外观设置'});
      await appearance.click();
      assert.ok(await page.isVisible('#front-alpha'));
      await appearance.click();
      assert.ok(await page.isVisible('#front-bind'));
    }
  }
  assert.deepEqual(errors,[]);
});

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
