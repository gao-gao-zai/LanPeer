import {useSyncExternalStore} from 'react';
import {Check,Monitor,Sun,Moon,RotateCcw} from 'lucide-react';

export type ThemePreference='system'|'light'|'dark';
export type InterfaceStyle='ink'|'rounded';
export type Density='comfortable'|'compact';
export type Appearance={theme:ThemePreference;style:InterfaceStyle;variation:boolean;density:Density};
const STORAGE='lanpeer-appearance:v1',EVENT='lanpeer:appearance-change';
const DEFAULTS:Appearance={theme:'system',style:'ink',variation:true,density:'comfortable'};
function readAppearance():Appearance{
 try{
   const old=localStorage.getItem('lanpeer-theme');
   const raw=JSON.parse(localStorage.getItem(STORAGE)||'null') as Partial<Appearance>|null;
   return {theme:raw?.theme==='system'||raw?.theme==='light'||raw?.theme==='dark'?raw.theme:old==='light'||old==='dark'?old:DEFAULTS.theme,
     style:raw?.style==='rounded'?'rounded':'ink',
     variation:typeof raw?.variation==='boolean'?raw.variation:true,
     density:raw?.density==='compact'?'compact':'comfortable'};
 }catch{return {...DEFAULTS}}
}
let current=readAppearance();
const media=matchMedia('(prefers-color-scheme: dark)');
function resolveTheme(theme:ThemePreference){return theme==='system'?(media.matches?'dark':'light'):theme}
function applyRoot(){
 const root=document.documentElement;
 root.dataset.theme=resolveTheme(current.theme);
 root.dataset.interfaceStyle=current.style;
 root.dataset.inkVariation=current.variation?'on':'off';
 root.dataset.density=current.density;
}
applyRoot();
media.addEventListener('change',()=>{if(current.theme==='system')applyRoot()});
const subscribe=(listener:()=>void)=>{window.addEventListener(EVENT,listener);return()=>window.removeEventListener(EVENT,listener)};
export function getAppearance(){return current}
export function useAppearance(){return useSyncExternalStore(subscribe,getAppearance,()=>DEFAULTS)}
export function setAppearance(next:Partial<Appearance>){
 const merged={...current,...next};
 if(merged.theme===current.theme&&merged.style===current.style&&merged.variation===current.variation&&merged.density===current.density)return;
 current=merged;
 try{
   localStorage.setItem(STORAGE,JSON.stringify(current));
   // Keep explicit choices readable by old versions; system remains preference, not fixed theme.
   if(current.theme==='system')localStorage.removeItem('lanpeer-theme');
   else localStorage.setItem('lanpeer-theme',current.theme);
 }catch{/* Session-local appearance remains available. */}
 applyRoot();window.dispatchEvent(new Event(EVENT));
}
export function resetAppearance(){setAppearance(DEFAULTS)}
// Stable, inexpensive pseudo-random values from semantic IDs, never from rendering or timers.
export function inkSeed(key:string){
 let n=2166136261;for(const c of key)n=Math.imul(n^c.charCodeAt(0),16777619);
 n=Math.imul(n^(n>>>16),0x7feb352d);n=Math.imul(n^(n>>>15),0x846ca68b);return ((n^(n>>>16))>>>0)/4294967296;
}
function StylePreview({kind}:{kind:InterfaceStyle}){
 const ink=kind==='ink';
 return <svg className="appearance-sample" viewBox="0 0 132 74" fill="none" aria-hidden="true">
  <rect x="3" y="4" width="126" height="66" rx="9" fill="var(--paper)" stroke="var(--line)"/>
  <path d="M41 4V70" stroke="var(--line)"/>
  {ink?<><path d="M7 17Q18 14 37 16L37 29Q26 31 7 28Z" fill="var(--selected-paper)" stroke="var(--ink)" strokeWidth="1.1"/><path d="M50 17Q52 12 66 14L89 13Q96 14 95 24Q94 30 85 29L53 30Q49 28 50 17Z" stroke="var(--ink)" strokeWidth="1.2"/><path d="M76 39Q80 34 92 36L117 35Q123 36 122 46Q121 51 112 51L79 50Q75 49 76 39Z" fill="var(--out-ink)"/><path d="M9 63Q24 58 35 62M51 59Q85 57 121 60" stroke="var(--accent)" strokeWidth="1.5" strokeLinecap="round"/></>:<><rect x="7" y="15" width="30" height="15" rx="5" fill="var(--selected-paper)"/><rect x="50" y="14" width="45" height="16" rx="7" stroke="var(--line)" fill="var(--surface)"/><rect x="76" y="35" width="46" height="16" rx="7" fill="var(--out-ink)"/><path d="M9 61H35M51 60H121" stroke="var(--accent)" strokeWidth="2" strokeLinecap="round"/></>}
  <path d="M12 37H32M12 45H32M12 53H25" stroke="var(--muted)" strokeOpacity=".55" strokeLinecap="round"/>
 </svg>
}
export function AppearanceSettings({motion,limited,setMotion,onReset}:{motion:'auto'|'none';limited:boolean;setMotion:(value:'auto'|'none')=>void;onReset?:()=>void}){
 const appearance=useAppearance();
 return <section className="settings-card appearance-settings" aria-label="外观设置">
  <div className="settings-section-heading"><h2>外观</h2><span>仅本机显示</span></div>
  <div className="preference-block"><div className="preference-label"><strong>主题</strong><p>可跟随操作系统，或固定浅色 / 深色。</p></div>
   <div className="appearance-options theme-options" role="group" aria-label="主题">
     {([['system','跟随系统',Monitor],['light','浅色',Sun],['dark','深色',Moon]] as const).map(([value,label,Icon])=><button className={'theme-card '+(appearance.theme===value?'selected':'')} type="button" aria-pressed={appearance.theme===value} key={value} onClick={()=>setAppearance({theme:value})}><Icon size={20}/><span>{label}</span>{appearance.theme===value&&<Check size={14} className="choice-check"/>}</button>)}
   </div>
  </div>
  <div className="preference-block"><div className="preference-label"><strong>界面风格</strong><p>所有页面使用统一的轮廓、控件和信息层级。</p></div>
   <div className="style-options" role="group" aria-label="界面风格">
    {([['ink','轻盈线描','柔和笔触 · 原版 I'],['rounded','标准圆角','规则圆角 · 简洁克制']] as const).map(([value,label,caption])=><button className={'style-choice '+(appearance.style===value?'selected':'')} type="button" key={value} aria-pressed={appearance.style===value} aria-label={label} onClick={()=>setAppearance({style:value})}><StylePreview kind={value}/><span><strong>{label}</strong><small>{caption}</small></span>{appearance.style===value&&<Check size={16} className="choice-check"/>}</button>)}
   </div>
   <label className="toggle-row preference-toggle"><div><strong>随机线条变化</strong><p>仅轻盈线描生效。切换目标或新消息出现时使用轻微种子变化；不会在后台刷新时抖动。</p></div><input type="checkbox" role="switch" aria-label="随机线条变化" checked={appearance.variation} onChange={e=>setAppearance({variation:e.target.checked})}/></label>
  </div>
  <div className="preference-block"><div className="motion-setting-title"><strong>界面动效</strong><span className="motion-state">{motion==='none'?'已关闭':limited?'自动简化':'已开启'}</span></div><p>独立于风格及线条变化；自动跟随系统并在设备压力较高时简化。</p>
   <div className="motion-choice" role="group" aria-label="界面动效">{([['auto','自动'],['none','无动画']] as const).map(([value,label])=><button type="button" key={value} aria-pressed={motion===value} className={motion===value?'selected':''} onClick={()=>setMotion(value)}><span>{label}</span>{motion===value&&<Check size={17}/>}</button>)}</div>
  </div>
  <div className="preference-block"><div className="preference-label"><strong>显示密度</strong><p>调整列表、消息与卡片间距，保持触控区域可用。</p></div><div className="motion-choice" role="group" aria-label="显示密度">{([['comfortable','舒适'],['compact','紧凑']] as const).map(([value,label])=><button type="button" key={value} aria-pressed={appearance.density===value} className={appearance.density===value?'selected':''} onClick={()=>setAppearance({density:value})}><span>{label}</span>{appearance.density===value&&<Check size={17}/>}</button>)}</div></div>
  <div className="appearance-reset"><div><strong>恢复外观默认</strong><p>仅重置主题、风格、线条、动效及密度，不修改头像、身份、传输设置或聊天记录。</p></div><button type="button" className="secondary" onClick={()=>{resetAppearance();setMotion('auto');onReset?.()}}><RotateCcw size={15}/>恢复外观默认值</button></div>
 </section>
}
