import { invoke } from '@tauri-apps/api/core';
import './sources.css';

export const groups = {
  cpu_group: ['cpu_usage','cpu_temp','cpu_power','cpu_freq','cpu_fan'],
  gpu_group: ['gpu_usage','gpu_temp','gpu_power','gpu_freq','gpu_fan','vram_used','vram_total'],
  ram_group: ['ram_usage','ram_used','ram_total','ram_temp'],
  network_group: ['upload','download'],
  date_group: ['calendar','weekday','clock','clock_short','date'],
  player_group: ['track','artist','album','progress'],
};
export const classic = [...groups.cpu_group.slice(0,4), ...groups.gpu_group.slice(0,4), 'ram_usage'];
const sensors = new Set([...classic, 'cpu_fan','gpu_fan','ram_temp','ram_used','ram_total','vram_used','vram_total','upload','download']);
export const hasSensor = key => sensors.has(key);
export const labels = {
  cpu_group:'CPU 组合', gpu_group:'GPU 组合', ram_group:'内存组合', network_group:'网速组合',
  date_group:'日期与时间', player_group:'播放器组合',

  cpu_usage: 'CPU 占用', cpu_temp: 'CPU 温度', cpu_power: 'CPU 功耗', cpu_freq: 'CPU 频率',
  gpu_usage: 'GPU 占用', gpu_temp: 'GPU 温度', gpu_power: 'GPU 功耗', gpu_freq: 'GPU 频率',
  ram_usage: '内存占用', clock: '时钟', date: '日期', clock_short: '时分', calendar: '年月日', weekday: '星期',
  cpu_fan: 'CPU 风扇', gpu_fan: 'GPU 风扇', ram_temp: '内存温度', upload: '上行网速',
  track: '歌曲名称', artist: '歌手', album: '专辑', progress: '播放进度', shortcut: '启动应用', wheel: '快捷轮盘',
  download: '下行网速', text: '自定义文字', music: '媒体键', volume: '音量控制', brightness: '屏幕亮度',
  system_keys: '系统开关',
  ram_used:'内存已用', ram_total:'内存总量', vram_used:'显存已用', vram_total:'显存总量',
};
const el = key => document.getElementById('source-'+key);
const dialog = el('dialog');
let session = 0;

// Edit a private draft. A refresh never mutates the saved configuration or
// replaces a focused select while its native options list is open.
export function editReadings(widget, commit) {
  if (dialog.open) return;
  const token = ++session;
  const group = groups[widget.metric];
  const metrics = group || (widget.metric ? [widget.metric] : classic);
  const sensorKeys = metrics.filter(hasSensor);
  const network = ['upload','download','network_group'].includes(widget.metric);
  const parts = group ? [...widget.parts] : [];
  const sources = {...widget.sources};
  const rows = new Map();
  let catalog, timer;
  const title = labels[widget.metric] || '经典表盘';
  el('title').textContent = title + (group ? ' · 子项设置' : ' · 数据源');
  el('layout').hidden = !group;
  el('columns').value = widget.columns || 0;
  el('caption').value = widget.caption || '';
  el('caption').placeholder = ['cpu_group','gpu_group'].includes(widget.metric) ? '自动显示硬件型号' : '使用默认名称';
  el('show').checked = widget.show_label;
  el('caption').disabled = !widget.show_label;
  el('show').onchange = () => { el('caption').disabled = !el('show').checked; };
  el('filter').hidden = el('auto').hidden = !sensorKeys.length;
  el('query').value = '';
  el('status').textContent = '正在读取…';
  el('hint').textContent = sensorKeys.length ? '正在获取可用来源…' : '勾选要显示的子项，用箭头调整顺序。';
  el('info').textContent = group ? '至少保留一项' : '仅影响当前' + (widget.metric ? '控件' : '表盘');

  function refreshRow(key, force = false) {
    const {select, reading} = rows.get(key);
    if (!select) return;
    const pool = catalog?.choices[key] || [];
    const selected = sources[key];
    const current = pool.find(item => item.id === selected);
    const firstReading = pool.length > 0 && !select.dataset.hasSources;
    if (force || firstReading || document.activeElement !== select) {
      const query = el('query').value.trim().toLowerCase();
      const cpuHeader = key === 'cpu_fan' && pool.some(s => s.id === 'pawn:ms7e49:CPU_FAN1' && s.text !== '—');
      const autoName = cpuHeader ? ' · CPU_FAN1' : network && catalog?.network_name ? ' · ' + catalog.network_name : '';
      const options = [new Option('自动选择' + autoName, '')];
      if (selected && !current) options.push(new Option((catalog ? '来源离线 · ' : '已指定 · ') + selected, selected));
      for (const item of pool) {
        if (item.id === selected || item.name.toLowerCase().includes(query)) {
          options.push(new Option(item.name + '  ·  ' + (item.text === '—' ? '暂无读数' : item.text), item.id));
        }
      }
      if (options.length === 1 && catalog) {
        const none = new Option(query ? '没有匹配的来源' : '未检测到兼容来源','');
        none.disabled = true;
        options.push(none);
      }
      select.replaceChildren(...options);
      select.dataset.hasSources = pool.length ? '1' : '';
      select.value = selected || '';
      select.title = select.selectedOptions[0]?.text || '';
    }
    const value = selected ? current?.text : catalog?.automatic[key];
    const ok = value && value !== '—';
    reading.textContent = ok ? value : !catalog ? '…' : selected && !current ? '来源离线' : '暂无读数';
    reading.classList.toggle('missing', Boolean(catalog && !ok));
  }
  function syncName() {
    if (network && catalog) {
      const adapter = k => {
        if (!sources[k]) return catalog.network_name || '网络未连接';
        const selected = catalog.choices[k]?.find(s => s.id === sources[k]);
        return selected?.adapter || selected?.name || '网卡离线';
      };
      const up = adapter('upload'), down = adapter('download');
      el('caption').placeholder = !parts.includes('upload') ? down :
        !parts.includes('download') || up === down ? up : '↑ ' + up + '  ↓ ' + down;
      return;
    }
    if (widget.metric !== 'gpu_group' || !catalog) return;
    const models = new Set(parts.map(k => sources[k]
      ? catalog.choices[k]?.find(item => item.id === sources[k])?.adapter || 'GPU'
      : catalog.gpu_name));
    el('caption').placeholder = models.size === 1 ? ([...models][0] || 'GPU') : 'GPU';
  }
  function refresh() {
    sensorKeys.forEach(key => refreshRow(key));
    syncName();
  }
  function drawRows() {
    el('list').replaceChildren();
    rows.clear();
    const order = group ? parts.concat(group.filter(k => !parts.includes(k))) : metrics;
    for (const [i,key] of order.entries()) {
      const row = document.createElement('div');
      const name = document.createElement('label');
      const active = !group || parts.includes(key);
      row.className = 'source-row' + (active ? '' : ' inactive');
      if (group) {
        const check = document.createElement('input');
        check.type = 'checkbox';
        check.checked = active;
        check.dataset.part = key;
        check.disabled = active && parts.length === 1;
        check.onchange = () => {
          if (check.checked) parts.push(key);
          else parts.splice(parts.indexOf(key),1);
          drawRows();
        };
        name.append(check);
      }
      name.append(labels[key]);
      row.append(name);
      let select, reading;
      if (hasSensor(key)) {
        select = document.createElement('select');
        select.setAttribute('aria-label', labels[key] + '数据源');
        select.dataset.source = key;
        select.disabled = !active;
        select.onchange = () => {
          if (select.value) sources[key] = select.value;
          else delete sources[key];
          select.title = select.selectedOptions[0].text;
          refreshRow(key);
          syncName();
        };
        select.onblur = () => refreshRow(key);
        reading = document.createElement('output');
        row.append(select,reading);
      } else {
        const hint = document.createElement('span');
        hint.textContent = widget.metric === 'player_group' ? 'Windows 媒体会话' : '系统时间';
        row.append(hint);
      }
      rows.set(key,{select,reading});
      if (group) {
        const buttons = document.createElement('div');
        for (const [move,direction,icon] of [['up',-1,'↑'],['down',1,'↓']]) {
          const b = document.createElement('button');
          b.textContent = icon;
          b.dataset[move] = key;
          b.title = (direction < 0 ? '上移' : '下移') + labels[key];
          b.disabled = !active || i+direction < 0 || i+direction >= parts.length;
          b.onclick = () => {
            parts.splice(i,1);
            parts.splice(i+direction,0,key);
            drawRows();
          };
          buttons.append(b);
        }
        row.append(buttons);
      }
      el('list').append(row);
    }
    refresh();
  }

  async function sample() {
    if (!dialog.open || token !== session) return;
    try {
      const result = await invoke('sensor_catalog',{metrics:sensorKeys,unit:widget.unit || 'auto'});
      if (!dialog.open || token !== session) return;
      catalog = result;
      if (widget.metric === 'cpu_group') el('caption').placeholder = catalog.cpu_name || 'CPU';
      el('status').textContent = catalog.hwinfo ? 'HWiNFO 共享内存已连接' : '未读到 HWiNFO 共享数据';
      const note = sensorKeys.some(k => ['cpu_temp','cpu_power'].includes(k)) && catalog.note;
      let fanHint = '';
      if (sensorKeys.includes('cpu_fan')) {
        const headers = catalog.choices.cpu_fan?.filter(s => s.id.startsWith('pawn:ms7e49:')) || [];
        if (headers.length) {
          el('status').textContent = 'MSI 主板 · ' + headers.length + ' 路' + (catalog.hwinfo ? ' · HWiNFO 已连接' : '');
          fanHint = '自动优先读取 CPU_FAN1。可手动选择水泵或机箱风扇。';
        } else if (catalog.fan_note) {
          el('status').textContent = catalog.hwinfo ? 'HWiNFO 共享内存已连接' : '主板风扇 · 等待读数';
          fanHint = catalog.fan_note + '。';
        } else if (!catalog.hwinfo) {
          el('status').textContent = '暂无风扇数据';
          fanHint = '请检查主板支持与 PawnIO 权限，或开启 HWiNFO 共享内存。';
        }
      }
      el('hint').textContent = (note ? note+'。' : '') +
        fanHint +
        (!catalog.hwinfo && sensorKeys.includes('ram_temp') ? '内存温度需要兼容的共享传感器。' : '') +
        '手动来源离线时保留绑定，屏幕显示横线。';
      if (network) {
        el('status').textContent = catalog.network_name ? '当前活跃 · ' + catalog.network_name : '网络未连接';
        el('hint').textContent = '自动选择收发总流量最大的网卡。可分别指定上传和下载网卡，或选择「所有活动网卡」查看合计。';
      }
      refresh();
    } catch (error) {
      if (token !== session) return;
      el('status').textContent = '采样失败';
      el('hint').textContent = String(error);
    }
    if (token === session && dialog.open) timer = setTimeout(sample,1500);
  }
  el('query').oninput = refresh;
  el('auto').onclick = () => {
    for (const key of sensorKeys) delete sources[key];
    el('query').value = '';
    refresh();
  };
  el('cancel').onclick = el('close').onclick = () => dialog.close();
  el('save').onclick = () => {
    const change = {sources};
    if (['cpu_fan','gpu_fan'].includes(widget.metric) && sources[widget.metric] !== widget.sources?.[widget.metric]) {
      const source = catalog?.choices[widget.metric]?.find(s => s.id === sources[widget.metric]);
      if (source?.unit === 'fan_percent') change.limit = 100;
      else if (widget.limit === 100) change.limit = 3000;
    }
    if (group) Object.assign(change,{parts,columns:+el('columns').value,caption:el('caption').value.trim(),show_label:el('show').checked});
    dialog.close();
    commit(change);
  };
  dialog.onclose = () => {
    clearTimeout(timer);
    if (token === session) ++session;
  };
  drawRows();
  dialog.showModal();
  el('list').scrollTop = 0;
  if (sensorKeys.length) sample();
}
