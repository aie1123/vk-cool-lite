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
  window.lastRevision=2;window.appliedRevision=1;
  window.login=false;window.pawnInstalls=0;
  const calculator={name:'计算器',target:'app:Microsoft.WindowsCalculator_8wekyb3d8bbwe!App',packaged:true};
  const desktop={name:'浏览器',target:'app:Browser',packaged:false};
  window.approvals=[];
  window.extension=null;
  window.driver='ready';window.installs=0;window.waiting=false;window.desktopTouch='off';
  window.options={fps:30,angle:0,landscape:960,portrait:1440};
  Object.assign(cfg, {background:'live.png'});
  window.saved=cfg;
  window.cooler={...structuredClone(cfg),square:true,background:'square.png'};
  window.bundles=[];
  window.plans=[{B:{...structuredClone(cfg),background:'demo.png'}},{}];
  window.revs=[1,1];
  window.writes=[];
  window.classic={pushing:true,media_kind:'builtin',media_path:null,brightness:80};
  window.configs=[];
  window.__TAURI_INTERNALS__ = {
    metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
    transformCallback:()=>1,
    async invoke(cmd, args={}) {
      const target=args.square?cooler:cfg;
      const panel=Number(Boolean(args.square));
      switch (cmd) {
        case 'get_state':
          window.classicReads++;
          return {config:structuredClone(window.classic),device:{device_name:'Cooler',connected:true},telemetry:window.readings ?? {}};
        case 'front_status':
          return {device_name:'Front LCD',connected:true,frames:3,revision:lastRevision,sent_revision:appliedRevision,cfg:structuredClone(target),
            desktop:args.square ? null : window.extension, desktop_touch:window.desktopTouch,
            desktop_options:structuredClone(window.options),desktop_waiting:window.waiting};
        case 'desktop_driver':
          if(args.install){window.installs++;window.driver='ready';}
          return [window.driver,'MIT License'];
        case 'front_desktop_options':window.options=args.options;return;
        case 'front_desktop_touch':window.desktopTouch=args.enabled?'calibrating':'off';return;
        case 'front_desktop':
          window.extension = args.enabled ? '960×360 · X 2560  Y 0' : null;
          return;
        case 'front_defaults': return {...structuredClone(target),widgets:[cpu,cpu,cpu]};
        case 'sensor_catalog': return window.sensorCatalog || {automatic:{},choices:{},hwinfo:false};
        case 'square_mode': window.classic.studio=args.studio;return;
        case 'square_swap_rb':window.classic.swap_rb=args.enabled;return;
        case 'apply_config':
          configs.push(args.newConfig);
          if (args.newConfig.media_path?.endsWith('cat.mp4')) throw new Error('媒体无法打开');
          window.classic=structuredClone(args.newConfig);
          return this.invoke('get_state');
        case 'front_apply': if (!args.square && !args.cfg.enabled) window.extension=null;Object.assign(target,structuredClone(args.cfg)); return;
        case 'front_preview': {
          const size=args.square?480*480*4:960*360*4;
          if (!args.draftView) return new ArrayBuffer(size);
          const bytes=new ArrayBuffer(size+8);
          new Uint32Array(bytes,0,2).set([1080,1080]);
          return bytes;
        }
        case 'get_preview_frame': return new ArrayBuffer(32+480*480*2);
        case 'front_library': {
          if (window.hold && !args.name) await new Promise(r=>{window.releaseLibrary=r;});
          if (args.name) {
            writes.push(args);
            if (Object.hasOwn(plans[panel],args.name) && args.expectedVersion!==String(revs[panel])) throw new Error('方案已变化');
            if (args.cfg) plans[panel][args.name]=structuredClone(args.cfg);
            else delete plans[panel][args.name];
            revs[panel]++;
          }
          return {items:structuredClone(plans[panel]),version:String(revs[panel])};
        }
        case 'front_bundle':
          if (args.cfg) {bundles.push(args.cfg);return true;}
          return {...structuredClone(target),background:'imported.jpg'};
        case 'plugin:dialog|open': return 'C:\\Media\\cat.mp4';
        case 'builtin_themes': return args.square
          ? [{id:'A005-01',name:'方屏示例',animated:false}]
          : [{id:'VK03-29',name:'梦境',animated:true},{id:'VK03-30',name:'落英',animated:false,widget_motion:true}];
        case 'builtin_thumbnail': return new ArrayBuffer(0);
        case 'builtin_scene':
          if(window.delays?.[args.id]) await new Promise(r=>setTimeout(r,window.delays[args.id]));
          return {...structuredClone(target),square:args.square,enabled:false,brightness:100,
            theme:args.id,frame_opacity:100,theme_motion:args.animated,
            background:'builtin://'+args.id+(args.animated && args.id==='VK03-29'?'.gif':'.png'),
            widgets:[{...cpu,metric:'cpu_freq',parts:[],style:'needle',unit:'MHz'}]};
        case 'installed_apps': return [desktop,calculator];
        case 'installed_icon':
        case 'front_icon': return new Uint8Array(64*64*4).fill(255).buffer;
        case 'approve_installed_application':
          window.approvals.push(args.target);
          return {name:calculator.name,target:args.target};
        case 'choose_application': return {name:'本地文件',target:'C:\\Apps\\Demo.exe'};
        case 'autostart':
          if(args.enabled!=null)window.login=args.enabled;
          return login?'on':'off';
        case 'install_pawnio':window.pawnInstalls++;throw new Error('测试安装失败');
        default: if (!cmd.startsWith('plugin:')) throw new Error(cmd);
      }
    },
  };
}

async function editor(t,deviceScaleFactor=1) {
  const browser = await chromium.launch({channel:'msedge'});
  t.after(()=>browser.close());
  const page = await browser.newPage({deviceScaleFactor,viewport:{width:1060,height:695}});
  page.setDefaultTimeout(4000);
  const errors = [];
  page.on('pageerror', e=>errors.push(e.message));
  await page.addInitScript(fixture);
  await page.route('**/*', route=>{
    const file = new URL(route.request().url()).pathname.slice(1) || 'index.html';
    if (file !== 'index.html' && !/^assets\/[\w-]+\.(js|css)$/.test(file)) return route.abort();
    return route.fulfill({path:path.join(process.env.VKLITE_TEST_DIST || path.resolve(__dirname,'../dist'),file)});
  });
  await page.goto('http://localhost/');
  await page.locator('#tab-front', {hasText:'Front LCD'}).click();
  await page.locator('[data-tool=layers]').click();
  return {page,errors};
}

module.exports = {editor,fixture};
