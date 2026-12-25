import {invoke} from '@tauri-apps/api/core';
import {confirmAction} from './decisions.js';

const id = key=>document.getElementById('front-'+key);
async function prepareDriver() {
  const [status,license] = await invoke('desktop_driver',{install:false});
  if (status === 'ready') return true;
  if (status === 'conflict') throw new Error('发现其他版本或已有的 MttVDD 配置，未覆盖。请先检查驱动与分辨率设置。');
  const modal = id('driver'), install = id('driver-install'), cancel = id('driver-cancel');
  const upgrade = status==='upgrade';
  id('driver-note').textContent = upgrade
    ? '检测到 Lite 的旧版分辨率配置。将备份原文件并更新为横竖各六档，使用 MttVDD 的程序共享此配置。无需重装驱动。'
    : status==='configure'
    ? '驱动已安装。将为副屏添加横竖各六档分辨率。'
    : '首次使用需要安装内置的 MttVDD 26.12.3 x64 签名驱动，并创建副屏分辨率配置。无需联网。';
  id('driver-license').textContent = 'https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/tag/26.12.3\n\n'+license;
  id('driver-state').textContent = '';
  install.textContent = upgrade?'更新分辨率并连接':status==='configure'?'配置并连接':'安装并连接';
  install.disabled = cancel.disabled = false;
  return new Promise(resolve=>{
    modal.oncancel = e=>{if(install.disabled)e.preventDefault();};
    modal.onclose=()=>resolve(modal.returnValue==='ready');
    cancel.onclick=()=>modal.close('cancel');
    install.onclick=async()=>{
      install.disabled = cancel.disabled = true;
      id('driver-state').textContent = upgrade?'正在备份并更新分辨率配置…':'正在准备驱动。如 Windows 提示，请核对发布者 SignPath Foundation。';
      try {
        const [result] = await invoke('desktop_driver',{install:true});
        if (result!=='ready') throw new Error('Windows 未确认副屏驱动，请检查系统提示。');
        modal.close('ready');
      } catch(err) {
        install.disabled = cancel.disabled = false;
        id('driver-state').textContent = String(err);
      }
    };
    modal.returnValue='cancel';
    modal.showModal();
  });
}

export function desktopControls({viewId,blocked,saving,invalidate,poll,toggle}) {
  let desktopBusy=false, desktopError='', attached=false, touchMode='off';
  let desktopOptions;
  const portrait = angle => angle === 90 || angle === 270;
  function showDesktopOptions(options) {
    desktopOptions = options;
    const vertical = portrait(options.angle);
    const space = id('space');
    if (space.dataset.vertical !== String(vertical)) {
      space.dataset.vertical = String(vertical);
      space.replaceChildren(...[960,1280,1440,1600,1728,1920].map(long=>{
        const short=long*3/8;
        const size=vertical ? short+'×'+long : long+'×'+short;
        const hint=long===960 ? ' · 原尺寸' : (vertical && long===1440 ? ' · 推荐' : '');
        return new Option(size+hint,String(long));
      }));
    }
    space.value=String(vertical ? options.portrait : options.landscape);
    id('angle').value=String(options.angle);
    id('desktop-fps').value=String(options.fps);
    id('landscape').hidden=options.angle===0;
  }


  function render(s, square, desktop) {
    attached=!square && s.desktop!=null;
    touchMode=s.desktop_touch || 'off';
    const live=s.connected && s.cfg.enabled;
    id('desktop').hidden = square;
    id('desktop').disabled = desktopBusy || (!attached && !live);
    id('desktop').textContent = attached && !desktop ? '断开待命副屏' : '扩展桌面';
    id('monitor').setAttribute('aria-pressed',String(!desktop));
    id('monitor').disabled=!desktop || desktopBusy;
    id('desktop').disabled ||= desktop;
    id('disconnect').disabled=desktopBusy;
    id('dimensions').textContent=desktop ? (s.desktop.split(' · ')[0] || '扩展桌面') : square ? '480 × 480' : '960 × 360';
    id('desktop').title = desktop ? '已连接扩展桌面' : attached ? '断开扩展桌面，恢复原有监控布局' : '临时接入 Windows 扩展桌面，首次可安装内置驱动';
    id('desktop').setAttribute('aria-pressed',String(desktop));
    id('desktop-waiting').hidden = !attached || desktop;
    id('desktop-panel').hidden = !desktop;
    id('desktop-mode').textContent = s.desktop || '正在连接虚拟显示器…';
    if (!desktopBusy && desktop) showDesktopOptions(s.desktop_options);
    const calibrating = touchMode === 'calibrating';
    for (const k of ['angle','space','desktop-fps','landscape']) id(k).disabled = desktopBusy || calibrating || !s.desktop;
    id('desktop-touch').disabled = desktopBusy || !s.desktop || touchMode === 'native';
    id('desktop-touch').textContent = ({calibrating:'取消校准',windows:'关闭桌面触摸',native:'系统原生触摸'})[touchMode] || '校准并开启触摸';
    id('desktop-hint').textContent = calibrating ? '请轻点前屏的蓝色圆心并抬手，完成三个点后再操作窗口。当前第 '+(1+(s.calibration_step||0))+' / 3 点。'
      : touchMode==='windows' ? 'Windows 单指触摸已开启，可点按、拖动或滑动。断开副屏后自动关闭。'
      : touchMode==='native' ? '触摸由 Windows 直接处理，Lite 不重复发送输入。'
      : '用 Win + Shift + ← / → 移动窗口。横竖屏分别记忆分辨率，数值越小，文字越大。';
    const issue = desktopError || s.desktop_error || (desktop && s.touch_error) || '';
    id('desktop-error').hidden = square || !issue;
    id('desktop-error').textContent = id('desktop-error').title = issue;
  }

  async function approveDetach(action) {
    const view=viewId();
    return await confirmAction(action,'Windows 将断开临时副屏，窗口可能移回主屏。想让副屏待命可按 Win + P 选择「仅电脑屏幕」。',action)
      && view===viewId() && attached;
  }
  id('toggle').onclick = async () => {
    if (attached && !await approveDetach('断开并暂停输出')) return;
    toggle();
  };
  async function desktopAction(action) {
    if (desktopBusy || blocked()) return;
    const view = viewId();
    desktopBusy = true;
    desktopError = '';
    id('toggle').disabled=true;
    for (const k of ['desktop','angle','space','desktop-fps','landscape','desktop-touch']) id(k).disabled = true;
    try {
      await saving();
      if (view !== viewId() || blocked()) return;
      invalidate();
      await action();
    } catch (err) {
      desktopError = String(err);
    } finally {
      desktopBusy = false;
      if (view === viewId()) await poll();
    }
  }
  id('monitor').onclick=id('disconnect').onclick=async()=>{
    if (attached && await approveDetach('断开副屏并恢复监控')) desktopAction(()=>invoke('front_desktop',{enabled:false}));
  };
  id('desktop').onclick = () => desktopAction(async()=>{
    const enabled = !attached;
    if (enabled ? !await prepareDriver() : !await approveDetach('断开待命副屏')) return;
    if (!blocked()) await invoke('front_desktop',{enabled});
  });
  function setDesktopOptions(change) {
    const options={...desktopOptions,...change};
    return desktopAction(()=>invoke('front_desktop_options',{options}));
  }
  id('angle').onchange=()=>setDesktopOptions({angle:Number(id('angle').value)});
  id('landscape').onclick=()=>setDesktopOptions({angle:0});
  id('desktop-fps').onchange=()=>setDesktopOptions({fps:Number(id('desktop-fps').value)});
  id('space').onchange=()=>setDesktopOptions({
    [portrait(desktopOptions.angle)?'portrait':'landscape']:Number(id('space').value)
  });
  id('desktop-touch').onclick = () => desktopAction(()=>invoke('front_desktop_touch',{enabled:touchMode==='off'}));
  return {render, busy:()=>desktopBusy};
}
