import {groups} from './sources.js';

const newSlots = n => Array.from({length:n},(_,i) => ({ name:'应用 ' + (i+1), target:null }));
export const isLauncher = metric => ['wheel','shortcut'].includes(metric);
function launcherStyle(metric) {
  const dial = metric === 'wheel';
  return {width:dial?112:124,height:112,size:22,show_text:true,show_label:true,
    style:'text',align:'center',font:'bold',color:[247,251,255],fill:[98,232,189],
    panel:16,alpha:100,glow:false,slots:newSlots(dial?6:1)};
}
export const interactive = ['shortcut','wheel','music','volume','brightness','system_keys'];
function groupStyle(metric) {
  const color = {
    cpu_group:[95,226,255], gpu_group:[121,245,197], ram_group:[198,178,255],
    network_group:[255,200,127], date_group:[145,199,255], player_group:[255,169,204]
  };
  const parts = groups[metric].slice(0,({
    cpu_group:4, gpu_group:4, ram_group:3, network_group:2, date_group:3, player_group:4
  })[metric]);
  const single = ['date_group','player_group'].includes(metric);
  return {parts,columns:single?1:0,caption:'',style:'text',show_label:true,show_text:true,
    size:32,width:410,height:single?196:parts.length>2?172:112,align:'center',font:'bold',
    fill:color[metric],color:[245,249,255],glow:false,panel:76,alpha:100};
}

export function configureMetric(w) {
  Object.assign(w,{slots:[],sources:{},parts:[],columns:0,unit:'auto'});
  if (w.style==='keys') w.style='text';
  if (groups[w.metric]) Object.assign(w,groupStyle(w.metric));
  if (w.caption === '自定义文字' || interactive.includes(w.metric)) w.caption = '';
  if (isLauncher(w.metric)) Object.assign(w,launcherStyle(w.metric));
  if (w.metric === 'system_keys') Object.assign(w,{
    width:280,height:46,size:24,style:'keys',align:'center',show_text:true,
    show_label:false,fill:[121,97,220],color:[255,255,255],alpha:100,panel:88,
  });
  if (w.metric === 'progress') Object.assign(w,{style:'bar',align:'center',size:26,width:282,height:70});
  if (w.metric === 'text') w.caption ||= '自定义文字';
  if (['music','volume','brightness'].includes(w.metric)) {
    Object.assign(w, {width:420,height:76,size:26,show_text:true,style:w.metric==='brightness'?'bar':'text'});
  }
  if (['clock','calendar','date','weekday','clock_short','text','track','artist','album'].includes(w.metric)) w.style = 'text';
  w.limit = ({cpu_power:200,gpu_power:400,cpu_freq:6000,gpu_freq:3000,cpu_fan:3000,gpu_fan:3000,clock:60,clock_short:60})[w.metric] || 100;
}


// A template always targets one panel. Geometry and defaults never use the active UI selection.
export function createTemplates(defaults, width, height) {
  const square=width===height;
  const clamp=(n,min,max)=>Math.min(max,Math.max(min,Math.round(n)));
  function fit(w) {
    w.width = clamp(w.width,w.metric==='system_keys'?200:32,width);
    w.height = clamp(w.height,w.metric==='system_keys'?36:20,height);
    w.x = clamp(w.x, 0, width-w.width);
    w.y = clamp(w.y, 0, height-w.height);
    return w;
  }
  function widget(metric,x,y,extras = {}) {
    return fit({...structuredClone(defaults.widgets[0]),metric,x,y,slots:[],sources:{},columns:0,parts:[],style:'text',align:'left',size:42,width:244,height:80,...extras});
  }
  function cards() {
    const card = (key,x,y,width,height,extra) => {
      const metric = key+'_group';
      return widget(metric,x,y,{...groupStyle(metric),width,height,...extra});
    };
    if (square) return [
      card('cpu',12,12,456,133,{columns:4,size:30}),
      card('gpu',12,155,456,133,{columns:4,size:30}),
      card('ram',12,298,202,105,{parts:['ram_usage','ram_used'],columns:2,size:26}),
      card('network',224,298,244,105,{columns:2,size:26}),
      card('date',12,413,456,55,{columns:3,show_label:false,size:29})
    ];
    return [
      card('cpu',16,16,458,192,{columns:2,size:39}),
      card('gpu',486,16,458,192,{columns:2,size:39}),
      card('ram',16,220,306,124,{columns:3,size:29}),
      card('network',334,220,306,124,{columns:2,size:29}),
      card('date',652,220,292,124,{show_label:false,size:30})
    ];
  }
  function template(name) {
    if (name === 'cards') return cards();
    const accents = [[95,226,255],[121,245,197],[198,178,255]].map((color,i)=>defaults.widgets[i]?.fill ?? color);
    const time = widget('clock',676,22,{size:58});
    if (name === 'empty') return [];
    if (name === 'nowplaying') {
      const line = (metric,y,size,h,extras) => widget(metric,square?28:37,y,{
        width:square?424:574, height:h, size, color:[238,245,255], align:square?'center':'left', ...extras
      });
      const lines = [
        line('track',square?53:31,square?49:52,86,{font:'bold',color:accents[0]}),
        line('artist',square?163:132,34,60),
        line('album',square?244:201,29,56,{color:[186,207,226]}),
        line('progress',square?340:268,28,66,{font:'mono',style:'bar',align:'center'})
      ];
      if (!square) lines.push(time,widget('music',638,146,{width:300,height:70,size:22}),
        widget('volume',638,229,{width:300,height:70,size:22}));
      else lines.push(widget('clock_short',160,414,{width:160,height:54,size:38,align:'center',font:'mono'}));
      return lines;
    }
    if (square) {
      const row = (metric,y,extras) => widget(metric,30,y,{width:420,height:94,size:48,align:'center',...extras});
      const clock = row('clock',36,{font:'mono',size:83});
      if (name === 'compact') return [clock,row('cpu_usage',181,{style:'bar'}),row('ram_usage',320,{style:'bar',fill:accents[2]})];
      if (name === 'network') return [clock,row('calendar',139,{size:38,height:60}),
        row('upload',219,{style:'bar',size:36,fill:[255,174,105]}),row('download',334,{style:'bar',size:36,fill:accents[1]})];
      if (name === 'rings') return ['cpu_usage','gpu_usage','ram_usage'].map((metric,i) =>
        widget(metric,[20,250,135][i],i===2?247:22,{width:210,height:210,style:i===2?'ball':'gauge',align:'center',fill:accents[i]}));
      return structuredClone(defaults.widgets);
    }
    if (name === 'launchers') return [
      widget('wheel',424,124,launcherStyle('wheel')),
      widget('shortcut',28,124,launcherStyle('shortcut')),
      widget('shortcut',168,124,{...launcherStyle('shortcut'),slots:[{name:'应用 2',target:null}]}),
      time,widget('calendar',676,125,{size:37}),widget('weekday',676,224,{size:40})];
    if (name === 'controls') return [time,widget('music',32,38,{width:535,height:74,size:30}),
      widget('volume',32,146,{width:535,height:74,size:30}),
      widget('brightness',32,238,{width:535,height:80,style:'bar'}),
      widget('calendar',676,132,{size:37}),widget('weekday',676,218,{size:42})];
    if (name === 'rings') return ['cpu_usage','gpu_usage','ram_usage'].map((metric,i) =>
      widget(metric, 36+i*310, 46, {width:266,height:266,size:70,style:i===2?'ball':'gauge',align:'center',
        fill:accents[i],color:[239,248,255]}));
    if (name === 'compact') return [time,widget('cpu_usage',34,36,{style:'bar',height:96}),
      widget('ram_usage',34,164,{style:'bar',height:96,fill:accents[2]})];
    if (name === 'network') return [widget('clock',50,84,{size:108,width:465,height:126,font:'mono'}),
      widget('calendar',54,218,{size:45,width:270}),widget('weekday',330,218,{size:45,width:160}),
      widget('upload',530,56,{width:388,height:104,style:'bar',fill:[255,174,105]}),
      widget('download',530,191,{width:388,height:104,style:'bar',fill:[88,221,247]})];
    return structuredClone(defaults.widgets);
  }
  return {fit, widget, template};
}
