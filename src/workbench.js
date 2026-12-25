const paths={
  screen:'M2 4H22V18H2Z M8 21H16 M12 18V21',
  chip:'M5 5H19V19H5Z M9 9H15V15H9Z M9 2V5 M15 2V5 M9 19V22 M15 19V22 M2 9H5 M2 15H5 M19 9H22 M19 15H22',
  settings:'M4 6H10 M15 6H20 M4 12H6 M11 12H20 M4 18H13 M18 18H20 M10 6a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0 -5 0 M6 12a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0 -5 0 M13 18a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0 -5 0',
  sun:'M7 12a5 5 0 1 0 10 0a5 5 0 1 0 -10 0 M12 1V3 M12 21V23 M1 12H3 M21 12H23 M4 4L6 6 M18 18L20 20 M4 20L6 18 M18 6L20 4',
  pause:'M8 5V19 M16 5V19',
  play:'M6 4L19 12L6 20Z',
  check:'M4 12L10 18L20 6',
  layers:'M2 7L12 2L22 7L12 12Z M2 12L12 17L22 12 M2 17L12 22L22 17',
  grid:'M3 3H10V10H3Z M14 3H21V10H14Z M3 14H10V21H3Z M14 14H21V21H14Z',
  photo:'M3 4H21V20H3Z M3 16L9 10L15 16L18 13L21 16 M14 8a1 1 0 1 0 2 0a1 1 0 1 0 -2 0',
  save:'M5 3H19V21L12 16L5 21Z',
  undo:'M4 5V11H10 M4 11Q9 4 15 7Q22 10 18 17Q16 20 10 19',
  redo:'M20 5V11H14 M20 11Q15 4 9 7Q2 10 6 17Q8 20 14 19',
  plus:'M5 12H19 M12 5V19',
  copy:'M9 9H20V20H9Z M5 15H3V3H15V5',
  trash:'M4 6H20 M6 6L7 21H17L18 6 M9 6V3H15V6 M10 10V17 M14 10V17',
  move:'M3 12H21 M12 3V21 M6 9L3 12L6 15 M18 9L21 12L18 15 M9 6L12 3L15 6 M9 18L12 21L15 18',
  close:'M6 6L18 18 M6 18L18 6',
  edit:'M3 21L4 16L17 3L21 7L8 20Z M14 6L18 10',
  eye:'M2 12Q12 -3 22 12Q12 27 2 12 M9 12a3 3 0 1 0 6 0a3 3 0 1 0 -6 0',
  arrow:'M5 12H19 M13 6L19 12L13 18'};

import {invoke} from '@tauri-apps/api/core';
import {version} from '../package.json';
import {groups, labels} from './sources.js';
import './workbench.css';

const get=id=>document.getElementById(id);
function icon(name) {
  const svg=document.createElementNS('http://www.w3.org/2000/svg','svg');
  svg.setAttribute('viewBox','0 0 24 24');
  svg.classList.add('icon');
  svg.setAttribute('aria-hidden','true');
  const path=document.createElementNS(svg.namespaceURI,'path');
  path.setAttribute('d',paths[name]);
  svg.append(path);
  return svg;
}

export function initWorkbench() {
  for (const el of document.querySelectorAll('[data-icon]')) el.prepend(icon(el.dataset.icon));
  for (const [id,name] of [['tab-front','screen'],['tab-cooler','chip']]) {
    const svg=icon(name);
    svg.setAttribute('fill','none');
    svg.setAttribute('stroke','black');
    svg.setAttribute('stroke-width','1.7');
    get(id).style.setProperty('--tab-icon','url("data:image/svg+xml,'+encodeURIComponent(new XMLSerializer().serializeToString(svg))+'")');
  }
  get('app-version').textContent='v'+version;
  get('settings').onclick=()=>get('settings-dialog').showModal();
  for (const btn of document.querySelectorAll('[data-diagnostics]')) btn.onclick=diagnostics;
  get('diagnostics-install').onclick=async event=>{
    const button=event.currentTarget;
    const ticket=diagnosticId;
    const info=get('diagnostics-action');
    button.disabled=true;
    info.textContent='正在启动 PawnIO 安装程序…';
    try {
      await invoke('install_pawnio');
      if(ticket===diagnosticId) info.textContent='安装完成后请重新打开诊断，检查读数。';
    } catch(err) {
      if(ticket===diagnosticId) info.textContent=String(err);
    } finally {
      button.disabled=false;
    }
  };
}

let diagnosticId=0;
async function diagnostics() {
  const ticket=++diagnosticId;
  const front=get('tab-front').getAttribute('aria-pressed')==='true';
  get('diagnostics-state').textContent=get('dev-text').title;
  get('diagnostics-sensors').textContent='正在检查读数…';
  get('diagnostics-driver').textContent='';
  get('diagnostics-action').textContent='';
  get('diagnostics-install').hidden=true;
  get('diagnostics').showModal();
  const [state,driver]=await Promise.allSettled([
    invoke('get_state'), front ? invoke('desktop_driver',{install:false}) : null
  ]);
  if (ticket!==diagnosticId || !get('diagnostics').open) return;
  if (state.status==='fulfilled') {
    const t=state.value.telemetry;
    const temp=t.cpu_temp==null ? t.cpu_temp_note || '暂无读数，可在控件里手动选择数据源' : t.cpu_temp+' °C';
    get('diagnostics-sensors').textContent='CPU 温度　'+temp+'\nPawnIO 用于读取 CPU 温度、功耗等传感器。'
      +'\n当前采样读取时间　'+new Date().toLocaleTimeString();
    get('diagnostics-install').hidden=t.cpu_temp!=null || t.cpu_temp_action!=='install_pawnio';
  } else get('diagnostics-sensors').textContent=String(state.reason);
  if (front) {
    const label=driver.status==='fulfilled' ? ({ready:'就绪',missing:'未安装',configure:'待配置',upgrade:'分辨率配置可更新',conflict:'发现配置冲突'})[driver.value[0]] : String(driver.reason);
    get('diagnostics-driver').textContent='MttVDD 虚拟显示驱动　'+(label||'待检查')+'\n仅扩展桌面需要此驱动，可从「扩展桌面」完成安装。';
  }
}

export function chooseWidget(options, choose) {
  const dialog=get('add-dialog'), query=get('add-query'), list=get('add-list');
  const categories=[
    ['组合控件',Object.keys(groups)],
    ['文字、日期与时间',['text',...groups.date_group]],
    ['CPU / GPU',[...groups.cpu_group,...groups.gpu_group.slice(0,5)]],
    ['内存、显存与网络',[...groups.ram_group,'vram_used','vram_total',...groups.network_group]],
    ['播放器',groups.player_group],
    ['实物触控',['shortcut','wheel','music','volume','brightness','system_keys']]
  ];
  const allowed=new Set(Array.from(options,option=>option.value));
  query.value='';
  query.oninput=()=>{
    list.replaceChildren();
    const q=query.value.trim().toLowerCase();
    for (const [title,items] of categories) {
      const keys=items.filter(key=>allowed.has(key)&&(labels[key]+' '+key+' '+title).toLowerCase().includes(q));
      if (!keys.length) continue;
      const heading=document.createElement('h3');
      heading.textContent=title;list.append(heading);
      for (const key of keys) {
        const button=document.createElement('button');
        button.textContent=labels[key];
        button.dataset.add=key;
        button.onclick=()=>{dialog.close();choose(key);};
        list.append(button);
      }
    }
    if (!list.childElementCount) list.textContent='无匹配控件';
  };
  query.oninput();
  dialog.showModal();
}
