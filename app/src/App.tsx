import {useId,useState,useEffect,useLayoutEffect,useRef,useCallback,useSyncExternalStore,type ReactNode,type FormEvent,type ClipboardEvent} from 'react';
import {AnimatePresence,motion,useReducedMotion as useSystemReducedMotion} from 'motion/react';
import {useBatch,takeFailed,submitBatch,type PendingAttachment} from './attachmentBatch';
import {Resend,Abandon} from './TransferDecisions';
import {IconButton,Modal} from './Widgets';
import {useQuickDrop,QuickDropSetting,type Preview} from './QuickDrop';
import {useMessageSelection,type MessageSelection} from './MessageSelection';
import {targetLabel,peerLabel} from './chatTargets';
import {useVirtualizer} from '@tanstack/react-virtual';
import {convertFileSrc} from '@tauri-apps/api/core';
import {useWindowChrome} from './WindowChrome';
import {join} from '@tauri-apps/api/path';
import {open,save} from '@tauri-apps/plugin-dialog';
import {MessageCircle,MonitorSmartphone,ArrowLeftRight,Settings as Cog,Search,Plus,Users,ShieldCheck,Link2,WifiOff,Paperclip,Folder,Send,MoreHorizontal,Download,ExternalLink,Trash2,CheckCheck,Clock,Pause,Play,X,Copy,FileText,ChevronDown,Minus,Square,ChevronLeft,AlertCircle,FolderDown,Image as ImageIcon,RefreshCw,ChevronRight,ArrowDown,LockKeyhole,MessageSquarePlus,UserRoundPlus,Monitor,Info,File,FolderOpen,ListChecks} from 'lucide-react';
import {Avatar,AvatarEditor} from './Avatar';
import {AppearanceSettings,getAppearance,inkSeed,useAppearance} from './Appearance';
import {usePairingController,NearbyPairing,PairSessionBody,PairNotice,pairActive,displayDeviceName} from './Pairing';
import {useData,call,native,android,formatBytes,messageStatus,time} from './state';
import type {Conversation,MessageView,PairPreview,PairSession,Snapshot,Discovery,Settings} from './types';

const windowsDesktop=native&&!android&&/Windows/i.test(navigator.userAgent);
type WindowsClipboard={kind:'none'}|{kind:'text';text:string}|{kind:'files';paths:string[]}|{kind:'image';name:string;bytes:number[]};
let attachmentSequence=0;
const basename=(path:string)=>path.split(/[\\/]/).filter(Boolean).at(-1)||path;
const imagePreview=(name:string,bytes:number[])=>{const ext=name.split('.').at(-1)?.toLowerCase();const mime=ext==='png'?'image/png':ext==='bmp'?'image/bmp':ext==='jpg'||ext==='jpeg'?'image/jpeg':ext==='webp'?'image/webp':ext==='gif'?'image/gif':null;if(!mime)return undefined;let binary='';for(let i=0;i<bytes.length;i+=8192)binary+=String.fromCharCode(...bytes.slice(i,i+8192));return 'data:'+mime+';base64,'+btoa(binary)};
type Page='chats'|'devices'|'transfers'|'settings';
const pages=[{id:'chats' as const,name:'聊天',icon:MessageCircle},{id:'devices' as const,name:'设备',icon:MonitorSmartphone},{id:'transfers' as const,name:'传输',icon:ArrowLeftRight},{id:'settings' as const,name:'设置',icon:Cog}];
const weakDevice=typeof navigator!=='undefined'&&((navigator.hardwareConcurrency>0&&navigator.hardwareConcurrency<=2)||(typeof (navigator as Navigator&{deviceMemory?:number}).deviceMemory==='number'&&(navigator as Navigator&{deviceMemory?:number}).deviceMemory!<=2));
let runtimeLimited=false;let budgetRaf=0;
const observeBudget=(listener:()=>void)=>{window.addEventListener('lanpeer:motion-budget',listener);return()=>window.removeEventListener('lanpeer:motion-budget',listener)};
type MotionPreference='auto'|'none';
const motionStorageKey='lanpeer-motion-preference';
let motionPreference:MotionPreference=(()=>{try{return localStorage.getItem(motionStorageKey)==='none'?'none':'auto'}catch{return 'auto'}})();
const observePreference=(listener:()=>void)=>{window.addEventListener('lanpeer:motion-pref',listener);return()=>window.removeEventListener('lanpeer:motion-pref',listener)};
function useMotionPreference(){return useSyncExternalStore(observePreference,()=>motionPreference,()=> 'auto' as MotionPreference)}
function setMotionPreference(next:MotionPreference){
 if(next===motionPreference)return;motionPreference=next;
 try{localStorage.setItem(motionStorageKey,next)}catch{/* session-only fallback */}
 if(next==='none'){
   document.documentElement.dataset.motion='limited';
   if(budgetRaf){cancelAnimationFrame(budgetRaf);budgetRaf=0}
   document.querySelectorAll('.ink-flight').forEach(el=>{el.getAnimations({subtree:true}).forEach(a=>a.cancel());el.remove()});
   document.querySelectorAll('.fresh-bubble').forEach(el=>el.classList.add('ink-arrived'));
 }
 window.dispatchEvent(new Event('lanpeer:motion-pref'));
}
function useReducedMotion(){const limited=useSyncExternalStore(observeBudget,()=>runtimeLimited,()=>false);const preference=useMotionPreference();return Boolean(useSystemReducedMotion()||weakDevice||limited||preference==='none')}
// Sample only on interaction. A hidden window or a wake-up frame is not a slow device.
let budgetRetryAt=0;
let healthySamples=0;
document.addEventListener('visibilitychange',()=>{
  if(budgetRaf)cancelAnimationFrame(budgetRaf);
  budgetRaf=0;
});
function watchMotionBudget(){
  if(motionPreference==='none'||weakDevice||budgetRaf||document.hidden||
     matchMedia('(prefers-reduced-motion: reduce)').matches||performance.now()<budgetRetryAt)return;
  let start=0,last=0,stalls=0;
  const tick=(t:number)=>{
    budgetRaf=0;
    if(document.hidden||motionPreference==='none'||matchMedia('(prefers-reduced-motion: reduce)').matches)return;
    if(!start){start=t;last=t}
    const gap=t-last;
    last=t;
    if(gap>65)stalls++;
    if(stalls>=2||gap>250){
      healthySamples=0;
      budgetRetryAt=t+10000;
      if(!runtimeLimited){runtimeLimited=true;window.dispatchEvent(new Event('lanpeer:motion-budget'))}
      return;
    }
    if(t-start<340){budgetRaf=requestAnimationFrame(tick);return}
    if(!runtimeLimited)return;
    healthySamples=stalls?0:healthySamples+1;
    if(healthySamples>=2){
      runtimeLimited=false;healthySamples=0;
      window.dispatchEvent(new Event('lanpeer:motion-budget'));
    }
  };
  budgetRaf=requestAnimationFrame(tick);
}
const flowEase=[.20,.72,.24,1] as const;
const flow={duration:.17,ease:flowEase};
const draftCache=new Map<string,string>();
const historyCache=new Map<string,MessageView[]>();
function rememberHistory(conversation:string,rows:MessageView[]){historyCache.delete(conversation);historyCache.set(conversation,rows.slice(-100));while(historyCache.size>12){const first=historyCache.keys().next().value;if(first)historyCache.delete(first);else break}}
function chatDate(t:number){if(!t)return '';const d=new Date(t),n=new Date();return d.toDateString()===n.toDateString()?time(t):new Intl.DateTimeFormat('zh-CN',{month:'numeric',day:'numeric'}).format(d)}
function dayLabel(t:number){const d=new Date(t);return d.toDateString()===new Date().toDateString()?'今天':new Intl.DateTimeFormat('zh-CN',{month:'long',day:'numeric',weekday:'short'}).format(d)}
// The line drawing is deliberately slight: no random geometry, layout shift, or per-frame path morph.
function InkLine({draw=false,className=''}:{draw?:boolean;className?:string}){const reduced=useReducedMotion(),rounded=useAppearance().style==='rounded';return <svg className={'ink-line '+className} width="100%" height="12" viewBox="0 0 108 12" preserveAspectRatio="none" aria-hidden="true"><motion.path d={rounded?"M2 6 H106":"M2 8 Q21 1 38 5 T71 8 T106 5"} fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" vectorEffect="non-scaling-stroke" initial={draw&&!reduced?{clipPath:'inset(0 100% 0 0)'}:false} animate={{clipPath:'inset(0 0% 0 0)'}} transition={{duration:reduced?0:.32,ease:'easeOut'}}/></svg>}
function InkOutline({kind='bubble',draw=false,className='',seedKey}:{kind?:'bubble'|'out'|'selection'|'file'|'composer';draw?:boolean;className?:string;seedKey?:string}){const reduced=useReducedMotion(),appearance=useAppearance();let d=kind==='selection'?'M3 19 Q4 4 18 4 C52 1 69 6 88 4 Q98 5 97 24 L98 77 Q97 97 86 97 C55 96 35 100 14 96 Q2 93 2 76 Z':kind==='out'?'M5 18 Q8 3 22 4 C50 0 75 4 88 5 Q98 5 97 20 L96 83 Q96 95 84 96 C69 98 35 94 17 97 Q3 95 2 80 Z':kind==='composer'?'M4 50 Q4 5 18 5 C45 2 62 5 85 4 Q98 4 98 50 Q98 96 83 96 C57 96 41 93 19 96 Q3 96 4 50 Z':kind==='file'?'M3 19 Q3 4 14 4 C33 2 52 4 88 3 Q97 4 97 20 L98 79 Q97 97 84 97 C50 93 40 98 12 96 Q3 94 2 81 Z':'M5 18 Q8 3 23 4 C48 5 70 1 89 5 Q98 6 97 22 L97 79 Q97 94 85 96 C66 95 34 99 17 96 Q3 97 3 80 Z';
// Semantic message ID selects a slight contour family; no changing geometry on polls.
if(appearance.style==='rounded')return null;
if(appearance.variation&&seedKey){
 const family=Math.floor(inkSeed(seedKey)*3);
 if(family===1)d=kind==='file'?'M3 21 Q2 5 15 4 C45 6 64 1 88 4 Q97 6 97 20 L97 78 Q97 95 84 96 C55 97 35 94 12 97 Q3 95 3 81 Z':kind==='out'?'M4 18 Q7 5 22 5 C50 2 77 7 88 4 Q98 5 98 22 L97 81 Q96 96 85 96 C65 94 33 99 17 96 Q3 95 3 79 Z':'M5 19 Q7 4 23 5 C49 7 69 2 89 4 Q97 5 97 22 L97 80 Q96 96 85 97 C65 93 35 98 17 95 Q3 96 3 80 Z';
 if(family===2)d=kind==='file'?'M3 20 Q4 5 15 4 C45 1 69 6 89 3 Q97 4 97 21 L98 79 Q97 96 85 97 C54 95 34 99 13 95 Q3 94 2 80 Z':kind==='out'?'M5 20 Q7 4 21 4 C50 6 71 1 88 5 Q98 6 97 20 L97 81 Q95 95 84 96 C63 99 37 94 17 96 Q3 95 2 79 Z':'M5 18 Q8 4 23 5 C48 2 70 6 89 4 Q98 5 97 23 L96 79 Q97 95 84 96 C65 97 36 94 17 97 Q3 95 3 80 Z';
}
return <svg className={'ink-outline ink-'+kind+' '+className} viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true"><path className="ink-fill" d={d}/><motion.path className="ink-stroke" d={d} fill="none" vectorEffect="non-scaling-stroke" initial={draw&&!reduced?{clipPath:'inset(0 100% 0 0)'}:false} animate={{clipPath:'inset(0 0% 0 0)'}} transition={{duration:reduced?0:.36,ease:'easeOut'}}/></svg>}
function BrandMark(){return <svg className="link-mark" width="28" height="28" viewBox="0 0 512 512" fill="none" aria-hidden="true"><rect x="8" y="8" width="496" height="496" rx="108" fill="#fdfdfc"/><g strokeLinejoin="round" strokeLinecap="round" strokeWidth="40"><path d="M 287,153 C 243,135 186,159 143,205 C 98,253 95,304 127,328 C 161,354 215,330 262,285 C 276,272 289,257 296,243" stroke="#f25e32"/><path d="M 219,361 C 267,380 326,355 371,308 C 415,260 419,212 388,187 C 357,161 301,183 254,228 C 241,241 228,257 221,273" stroke="#212838"/></g></svg>}
function SketchIcon({name,size=24}:{name:Page;size?:number}){const rounded=useAppearance().style==='rounded';if(rounded){const Icon=pages.find(p=>p.id===name)!.icon;return <Icon size={size} strokeWidth={1.8} aria-hidden="true"/>}return <svg width={size} height={size} viewBox="0 0 28 28" fill="none" aria-hidden="true" stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round" strokeLinecap="round">{name==='chats'?<path d="M5 21L3 25l7-3c7 2 15-3 15-10C25 4 17 2 11 4 3 6 2 15 5 21z"/>:name==='devices'?<><path d="M5 5l17-.2.3 14L5 19z"/><path d="M5 19L2 23l23-.2-3-4M8 23h13"/></>:name==='transfers'?<><path d="M4 9l19-.2-5-5m5 5-5 5M24 19L5 19l5 5m-5-5 5-5"/></>:<><path d="M11 4l1-2 4 .1 1 3 3 1 3-1 2 4-2 2 .1 4 2 2-2 4-3-1-3 2-1 3-4-.2-1-3-3-1-3 1-2-4 2-2-.1-4-2-2 2-4 3 1z"/><circle cx="14" cy="14" r="4.2"/></>}</svg>}
function Nav({page,pending,navigate,compact=false,inactive=false}:{page:Page;pending:number;navigate:(p:Page)=>void;compact?:boolean;inactive?:boolean}){
 const reduced=useReducedMotion(),appearance=useAppearance();const nav=useRef<HTMLElement>(null);const [ink,setInk]=useState<{x:number;scale:number;target:Page}|null>(null);
 useLayoutEffect(()=>{const el=nav.current;if(!el)return;const update=()=>{const button=el.querySelector<HTMLElement>('[aria-current="page"]');if(!button||!el.clientWidth)return;const a=el.getBoundingClientRect(),b=button.getBoundingClientRect();const x=b.left-a.left+b.width/2-32;const scale=Math.min(1.15,Math.max(.72,(b.width-12)/64));setInk(prev=>prev&&prev.target===page&&Math.abs(prev.x-x)<.1&&Math.abs(prev.scale-scale)<.01?prev:{x,scale,target:page})};update();const ro=new ResizeObserver(update);ro.observe(el);return()=>ro.disconnect()},[page]);
 return <nav ref={nav} inert={inactive} className={'ink-nav '+(compact?'compact-nav':'desktop-nav')} aria-label="主导航">{pages.map(({id,name})=><button key={id} type="button" aria-label={name} title={name} onClick={()=>navigate(id)} className={'rail-button '+(page===id?'active':'')} aria-current={page===id?'page':undefined}><SketchIcon name={id}/><span>{id==='chats'?'消息':name}</span>{id==='transfers'&&pending>0&&<i>{pending>9?'9+':pending}</i>}</button>)}{ink&&(appearance.style==='rounded'?<motion.span className="standard-nav-track" aria-hidden="true" initial={false} animate={{x:ink.x,scaleX:ink.scale}} transition={reduced?{duration:0}:flow}/>:<NavInk key={appearance.variation?"varied":"fixed"} pos={ink.x+32} targetKey={ink.target} variation={appearance.variation} reduced={reduced}/>)}</nav>
}
function navTravelProgress(x:number){
 const f=clamp01(x),ramp=.18,v=1/(1-ramp);
 return f<ramp?v*f*f/(2*ramp):f>1-ramp?1-v*(1-f)*(1-f)/(2*ramp):v*(f-ramp/2);
}
type NavTarget={pos:number;seed:number;shape:Point[]};
type NavRoute={route:Arc;origin:Point[];dest:Point[];oldLength:number;newLength:number;duration:number;frame:(progress:number)=>Point[]};
function navTarget(pos:number,seed:number):NavTarget{return {pos,seed,shape:navStrand(pos,8,0,0,seed)}}
function orientNav(points:Point[],direction:number){return (points.at(-1)!.x-points[0].x)*direction>=0?points:[...points].reverse()}
function makeNavRoute(start:NavTarget,end:NavTarget):NavRoute{
 const dir=Math.sign(end.pos-start.pos)||1,origin=orientNav(start.shape,dir),dest=orientNav(end.shape,dir);
 const a=origin.at(-1)!,b=dest[0],dx=b.x-a.x,gap=Math.abs(dx);
 const knots:Point[]=[a];
 const sign=(Math.floor(end.seed*4)%2===0?1:-1);
 // The path stays in the navigation gutter. For long journeys two
 // gentle bends let the head and tail visibly travel the same curve.
 if(gap>112){knots.push(P(lerp(a.x,b.x,.34),8-sign*(2.4+end.seed*1.5)),P(lerp(a.x,b.x,.68),8+sign*(2.4+end.seed*1.5)))}
 else knots.push(P(lerp(a.x,b.x,.5),8+sign*(2.0+end.seed*1.4)));
 knots.push(b);
 const incoming=origin.at(-2)??a,outgoing=dest[1]??b;
 const startSlope=(a.y-incoming.y)/(a.x-incoming.x||dir),endSlope=(outgoing.y-b.y)/(outgoing.x-b.x||dir);
 const control=(point:Point,slope:number,x:number)=>{
   let safeX=x;if(Math.abs(slope*x)>3.9)safeX=Math.sign(x)*3.9/Math.abs(slope);
   return P(point.x+safeX,point.y+slope*safeX);
 };
 const link=[a];
 for(let i=1;i<knots.length;i++){
   const u=knots[i-1],v=knots[i],step=(v.x-u.x)*.34;
   const c1=i===1?control(u,startSlope,step):P(u.x+step,u.y);
   const c2=i===knots.length-1?control(v,endSlope,-step):P(v.x-step,v.y);
   for(let j=1;j<=32;j++)link.push(cubic(u,c1,c2,v,j/32));
 }
 const A=arc(origin),B=arc(dest),route=arc([...origin,...link.slice(1),...dest.slice(1)]);
 const duration=Math.round(Math.max(315,Math.min(475,240+Math.abs(end.pos-start.pos)*.70)));
 return {route,origin,dest,oldLength:A.length,newLength:B.length,duration,frame(progress:number){
   const q=clamp01(progress);if(q===0)return origin;if(q===1)return dest;
   const head=lerp(A.length,route.length,q),length=lerp(A.length,B.length,q);
   // Every material point follows this SAME immutable path, offset only
   // by arc length. The tail cannot cut a corner or invent another curve.
   return arcWindow(route,head-length,head);
 }};
}
type NavRun={a:NavTarget;b:NavTarget;route:NavRoute;progress:number;from:number;to:number;startMs:number;ms:number;settling:boolean};
class NavFollowController{
 stable:NavTarget;latest:NavTarget;run:NavRun|null=null;
 routeCount=0;maxRoute=0;
 constructor(pos:number,seed:number){this.stable=navTarget(pos,seed);this.latest=this.stable}
 same(a:NavTarget,b:NavTarget){return Math.abs(a.pos-b.pos)<.35}
 private begin(target:NavTarget,now:number,catchUp=false){
   // Tiny changes are layout/resize corrections, not navigation jumps.
   if(Math.abs(this.stable.pos-target.pos)<67){this.stable=target;this.run=null;return}
   const route=makeNavRoute(this.stable,target);this.routeCount++;this.maxRoute=Math.max(this.maxRoute,route.route.length);
   this.run={a:this.stable,b:target,route,progress:0,from:0,to:1,startMs:now,ms:catchUp?Math.min(265,route.duration):route.duration,settling:false};
 }
 private retween(r:NavRun,to:number,now:number,settling:boolean){
   if(r.to===to&&r.settling===settling)return;
   r.from=r.progress;r.to=to;r.startMs=now;r.ms=Math.max(55,Math.min(settling?145:Infinity,Math.abs(to-r.progress)*r.route.duration));r.settling=settling;
 }
 select(pos:number,seed:number,now:number,reduced=false){
   const target=Math.abs(pos-this.latest.pos)<.35?this.latest:navTarget(pos,seed);this.latest=target;
   if(reduced){this.run=null;this.stable=target;return this.stable.shape}
   this.step(now);
   const r=this.run;
   if(!r){if(!this.same(this.stable,target))this.begin(target,now);return this.step(now)}
   // Preserve the active route rather than appending a second route.
   // A reversal uses the same material curve backwards; an unrelated click
   // only changes the latest pending destination until a clean endpoint.
   if(this.same(target,r.a)){this.latest=r.a;this.retween(r,0,now,true)}
   else if(this.same(target,r.b)){this.latest=r.b;this.retween(r,1,now,r.settling)}
   else if(!r.settling)this.retween(r,r.progress<.5?0:1,now,true);
   return r.route.frame(r.progress);
 }
 step(now:number):Point[]{
   const r=this.run;if(!r)return this.stable.shape;
   const f=clamp01((now-r.startMs)/r.ms),q=lerp(r.from,r.to,navTravelProgress(f));r.progress=q;
   if(f<1)return r.route.frame(q);
   this.stable=r.to<.5?r.a:r.b;this.run=null;
   if(!this.same(this.stable,this.latest))this.begin(this.latest,now,true);
   const next=this.run as NavRun|null;return next?next.route.frame(0):this.stable.shape;
 }
}
function NavInk({pos,targetKey,variation,reduced}:{pos:number;targetKey:Page;variation:boolean;reduced:boolean}){
 const path=useRef<SVGPathElement>(null),controller=useRef<NavFollowController|null>(null);
 const [initialSeed]=useState(()=>variation?inkSeed('nav:'+targetKey):.10);
 const seed=useRef(initialSeed),previousKey=useRef(targetKey),sequence=useRef(0),lastPos=useRef(pos),raf=useRef(0),generation=useRef(0);
 useLayoutEffect(()=>{
   const el=path.current;if(!el)return;if(raf.current)cancelAnimationFrame(raf.current);const token=++generation.current;
   const changed=targetKey!==previousKey.current,resized=Math.abs(pos-lastPos.current)>.35&&!changed;
   if(changed){previousKey.current=targetKey;if(variation)seed.current=newInkSeed(seed.current,'nav:'+targetKey,++sequence.current)}
   lastPos.current=pos;
   if(resized)controller.current=new NavFollowController(pos,seed.current);
   const c=controller.current??(controller.current=new NavFollowController(pos,seed.current));
   const paint=(pts:Point[])=>el.setAttribute('d',strokeD(pts));
   paint(c.select(pos,seed.current,performance.now(),reduced));
   const tick=(ts:number)=>{if(token!==generation.current)return;paint(c.step(ts));if(c.run&&!reduced)raf.current=requestAnimationFrame(tick);else raf.current=0};
   if(c.run&&!reduced)raf.current=requestAnimationFrame(tick);
   return()=>{generation.current++;if(raf.current)cancelAnimationFrame(raf.current);raf.current=0};
 },[pos,targetKey,variation,reduced]);
 return <svg className="material-nav-line" aria-hidden="true"><path ref={path} stroke="var(--accent)" className="material-nav-stroke" fill="none" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round"/></svg>
}
function ConversationOutline({activeId,listRef,revision}:{activeId:string|null;listRef:React.RefObject<HTMLDivElement|null>;revision:string}){
 const reduced=useReducedMotion(),appearance=useAppearance();const [pos,setPos]=useState<(InkRect&{id:string})|null>(null);
 useLayoutEffect(()=>{
   let raf=0;let observer:ResizeObserver|null=null;
   const mount=()=>{
     const list=listRef.current;if(!list){raf=requestAnimationFrame(mount);return}
     const find=()=>activeId?Array.from(list.querySelectorAll<HTMLElement>('[data-chat-id]')).find(x=>x.dataset.chatId===activeId):undefined;
     const update=()=>{const row=find();if(!row||!list.clientWidth){setPos(null);return}
       const rect=row.getBoundingClientRect(),parent=list.getBoundingClientRect();
       const next={id:activeId!,x:rect.left-parent.left+list.scrollLeft-1,y:rect.top-parent.top+list.scrollTop+2,width:rect.width+2,height:rect.height-4};
       setPos(prev=>prev&&prev.id===next.id&&sameRect(prev,next)?prev:next);
     };
     update();const ro=new ResizeObserver(update);observer=ro;ro.observe(list);const target=find();if(target)ro.observe(target);
   };mount();return()=>{cancelAnimationFrame(raf);observer?.disconnect()}
 },[activeId,revision,listRef,appearance.density]);
 if(!pos||pos.width<=4||pos.height<=4)return null;
 return appearance.style==='rounded'?<motion.div className="regular-selection-frame" aria-hidden="true" initial={false} animate={{x:pos.x,y:pos.y,width:pos.width,height:pos.height}} transition={reduced?{duration:0}:flow}/>:<TravelInk key={appearance.variation?'varied':'fixed'} pos={pos} targetKey={pos.id} variation={appearance.variation} reduced={reduced}/>
}
type InkRect={x:number;y:number;width:number;height:number};
type Point={x:number;y:number};
type Arc={pts:Point[];dist:number[];length:number};
const P=(x:number,y:number):Point=>({x,y});
const lerp=(a:number,b:number,t:number)=>a+(b-a)*t;
const mix=(a:Point,b:Point,t:number)=>P(lerp(a.x,b.x,t),lerp(a.y,b.y,t));
const clamp01=(x:number)=>Math.max(0,Math.min(1,x));
const smooth=(x:number)=>{const t=clamp01(x);return t*t*(3-2*t)};
function cubic(a:Point,b:Point,c:Point,d:Point,t:number){const u=1-t;return P(u*u*u*a.x+3*u*u*t*b.x+3*u*t*t*c.x+t*t*t*d.x,u*u*u*a.y+3*u*u*t*b.y+3*u*t*t*c.y+t*t*t*d.y)}
function arc(points:Point[]):Arc{const pts=points.filter((p,i)=>!i||Math.hypot(p.x-points[i-1].x,p.y-points[i-1].y)>.0001),dist=[0];for(let i=1;i<pts.length;i++)dist.push(dist[i-1]+Math.hypot(pts[i].x-pts[i-1].x,pts[i].y-pts[i-1].y));return {pts,dist,length:dist.at(-1)||0}}
function pointAt(a:Arc,l:number){if(l<=0)return a.pts[0];if(l>=a.length)return a.pts.at(-1)!;let low=0,hi=a.pts.length-1;while(hi-low>1){const mid=(low+hi)>>1;if(a.dist[mid]<l)low=mid;else hi=mid}return mix(a.pts[low],a.pts[hi],(l-a.dist[low])/(a.dist[hi]-a.dist[low]))}
// One continuous arc-length window moves along a single route: the leading
// endpoint advances exactly as far as the trailing endpoint. No erase/reveal.
function arcWindow(route:Arc,from:number,to:number){
 from=Math.max(0,Math.min(route.length,from));to=Math.max(from,Math.min(route.length,to));
 const pts=[pointAt(route,from)];for(let i=1;i<route.pts.length-1;i++)if(route.dist[i]>from&&route.dist[i]<to)pts.push(route.pts[i]);pts.push(pointAt(route,to));return pts
}
function strokeD(pts:Point[]){return pts.map((p,i)=>(i?'L':'M')+p.x.toFixed(2)+' '+p.y.toFixed(2)).join(' ')}
// Same calm fixed contour as I, with a purposeful seam at the right side.
function outline(r:InkRect){
 const q=(x:number,y:number)=>P(r.x+r.width*x/100,r.y+r.height*y/100);
 const start=q(98,51);const segments=[
  [q(98,68),q(98,83),q(95,90)], [q(93,96),q(88,96),q(83,97)],
  [q(65,96),q(34,100),q(13,96)], [q(5,95),q(2,90),q(2,80)],
  [q(2,62),q(3,39),q(3,23)], [q(3,10),q(7,4),q(18,4)],
  [q(42,1),q(68,5),q(87,5)], [q(95,5),q(98,11),q(98,23)], [q(98,33),q(98,43),start]
 ];const points=[start];let prev=start;
 for(const [b,c,d] of segments){for(let j=1;j<=15;j++)points.push(cubic(prev,b,c,d,j/15));prev=d}
 return points;
}
function newInkSeed(previous:number,key:string,sequence:number,oldForRow?:number){
 const prior=Math.floor(previous*4),row=oldForRow===undefined?-1:Math.floor(oldForRow*4);
 const choices=[0,1,2,3].filter(n=>n!==prior&&n!==row);
 return (choices[Math.floor(inkSeed(key+':'+sequence+':family')*choices.length)]+inkSeed(key+':'+sequence+':detail'))/4;
}
function variedOutline(rect:InkRect,seed:number){
 const base=outline(rect),res=arc(base),n=base.length-1;
 const family=Math.floor(seed*4),detail=seed*4-family;
 // Controlled families: arched, asymmetric, reverse arch and gentle wave.
 const phase=family*Math.PI/2+(detail-.5)*.62,phase2=family*Math.PI/2+detail*1.8;
 const amp=4.1+detail*1.3,amp2=1.25+detail*.7;
 const bent=base.slice(0,n).map((p,i)=>{
   const prev=base[(i+n-1)%n],next=base[(i+1)%n],dx=next.x-prev.x,dy=next.y-prev.y,mag=Math.hypot(dx,dy)||1;
   const u=res.dist[i]/res.length;const wave=amp*Math.sin(2*Math.PI*u*2+phase)+amp2*Math.sin(2*Math.PI*u*3+phase2)+1.75*Math.cos(2*Math.PI*u+phase);const distanceToSeam=Math.min(u,1-u)*res.length;const envelope=smooth((distanceToSeam-25)/44);const offset=lerp(.7*Math.sin(phase),wave,envelope);
   return P(p.x-dy/mag*offset,p.y+dx/mag*offset);
 });
 bent.push({...bent[0]});
 const L=arc(bent).length,scale=res.length/L,c=centroid(bent);
 let result=bent.map(p=>P(c.x+(p.x-c.x)*scale,c.y+(p.y-c.y)*scale));
 const shift=Math.max(0,1-Math.min(...result.map(p=>p.y)));if(shift)result=result.map(p=>P(p.x,p.y+shift));
 return result;
}
function centroid(pts:Point[]){return P(pts.reduce((a,b)=>a+b.x,0)/pts.length,pts.reduce((a,b)=>a+b.y,0)/pts.length)}
function normalizedAngle(a:number,ref:number){return a+Math.round((ref-a)/(2*Math.PI))*Math.PI*2}
type Rope={angles:number[];weights:number[];length:number;center:Point};
function ropeModel(points:Point[],segments=140):Rope{
 const r=arc(points);
 const pts=Array.from({length:segments+1},(_,i)=>pointAt(r,r.length*i/segments));
 const angles:number[]=[],lens:number[]=[];
 for(let i=1;i<pts.length;i++){const dx=pts[i].x-pts[i-1].x,dy=pts[i].y-pts[i-1].y;let a=Math.atan2(dy,dx);if(angles.length)a=normalizedAngle(a,angles.at(-1)!);angles.push(a);lens.push(Math.hypot(dx,dy))}
 const length=lens.reduce((a,b)=>a+b,0);return {angles,weights:lens.map(x=>x/length),length,center:centroid(pts)}
}
function chain(angles:number[],weights:number[],center:Point,length:number){
 const pts=[P(0,0)],total=weights.reduce((a,b)=>a+b,0);
 for(let i=0;i<angles.length;i++){const prev=pts[i];const l=length*weights[i]/total;pts.push(P(prev.x+Math.cos(angles[i])*l,prev.y+Math.sin(angles[i])*l))}
 const c=centroid(pts);return pts.map(q=>P(q.x+center.x-c.x,q.y+center.y-c.y));
}
function blendRope(a:Rope,b:Rope,t:number,center:Point,length:number){
 const offset=normalizedAngle(b.angles[0],a.angles[0])-b.angles[0];
 return chain(a.angles.map((x,i)=>lerp(x,b.angles[i]+offset,t)),a.weights.map((x,i)=>lerp(x,b.weights[i],t)),center,length);
}
// Open, single, roughly horizontal hairpin. Same string is bent into this
// continuous curve (rather than being trimmed or redrawn).
function hairpin(r:InkRect){
 const w=r.width, h=Math.max(45,r.height*1.14),cy=r.y+r.height/2, x=r.x;
 let prev=P(x+w*.88,cy+h*.82);const pts=[prev];
 const seg=[
 [P(x+w*.72,cy+h*.53),P(x+w*.37,cy+h*1.10),P(x+w*.20,cy+h*.70)],
 [P(x+w*.035,cy+h*.35),P(x+w*.045,cy-h*.47),P(x+w*.16,cy-h*.70)],
 [P(x+w*.35,cy-h*1.03),P(x+w*.63,cy-h*.44),P(x+w*.87,cy-h*.91)]
 ];
 for(const [b,c,d] of seg){for(let j=1;j<=40;j++)pts.push(cubic(prev,b,c,d,j/40));prev=d}
 return pts;
}
function navStrand(x:number,y:number,bend:number,direction:number,seed=0){
 const N=42,angles=Array.from({length:N},(_,i)=>{const q=i/(N-1);const family=Math.floor(seed*4),detail=seed*4-family;return -.36*Math.cos(q*2*Math.PI+family*Math.PI/2+detail*.26)+.10*Math.sin(q*Math.PI*4+family*.95)+bend*Math.sin(q*2*Math.PI+direction*.5)});return chain(angles,Array(N).fill(1/N),P(x,y),66);
}
type InkTarget={rect:InkRect;shape:Point[];seed:number};
type InkRun={start:InkTarget;end:InkTarget;origin:Point[];destination:Point[];route:Arc;oldLength:number;bridgeLength:number;newLength:number;normalMs:number;progress:number;from:number;to:number;started:number;ms:number;settling:boolean};
const sameRect=(a:InkRect,b:InkRect)=>Math.abs(a.x-b.x)<.5&&Math.abs(a.y-b.y)<.5&&Math.abs(a.width-b.width)<.5&&Math.abs(a.height-b.height)<.5;
function TravelInk({pos,targetKey,variation,reduced}:{pos:InkRect;targetKey:string;variation:boolean;reduced:boolean}){
 const svg=useRef<SVGSVGElement>(null),trace=useRef<SVGPathElement>(null),priorFill=useRef<SVGPathElement>(null),nextFill=useRef<SVGPathElement>(null),nib=useRef<SVGCircleElement>(null);
 const [initialSeed]=useState(()=>variation?inkSeed('selection:'+targetKey):.10);
 const seed=useRef(initialSeed),previousKey=useRef(targetKey),sequence=useRef(0),rowSeeds=useRef(new Map<string,number>());const [initialTarget]=useState<InkTarget>(()=>({rect:pos,shape:variation?variedOutline(pos,seed.current):outline(pos),seed:seed.current}));const initial=useRef(initialTarget);
 const stable=useRef(initial.current),latest=useRef(initial.current),run=useRef<InkRun|null>(null),raf=useRef(0),mounted=useRef(false),reduceNow=useRef(reduced);reduceNow.current=reduced;
 const paint=(pts:Point[],oldOpacity:number,newOpacity:number,travel:boolean,tip:boolean)=>{
   trace.current?.setAttribute('d',strokeD(pts)+(travel?'':' Z'));
   if(priorFill.current)priorFill.current.style.opacity=String(oldOpacity);
   if(nextFill.current)nextFill.current.style.opacity=String(newOpacity);
   const end=pts.at(-1)!,start=pts[0],gap=Math.hypot(end.x-start.x,end.y-start.y);
   if(nib.current){nib.current.setAttribute('cx',String(end.x));nib.current.setAttribute('cy',String(end.y));nib.current.setAttribute('opacity',travel&&tip?String(Math.min(.9,gap/22)):'0')}
   if(svg.current){svg.current.dataset.travel=travel?'open':'closed';const host=svg.current.parentElement;if(host)host.dataset.inkMotion=travel?'open':'closed'}
 };
 const commit=(target:InkTarget)=>{
    stable.current=target;priorFill.current?.setAttribute('d',strokeD(target.shape)+' Z');nextFill.current?.setAttribute('d',strokeD(target.shape)+' Z');paint(target.shape,0,1,false,false);
 };
 const cancel=()=>{if(raf.current)cancelAnimationFrame(raf.current);raf.current=0;run.current=null};
 const retween=(r:InkRun,to:number,settling:boolean)=>{
    // No new route is added. Retrace the same exact physical strand to its
    // nearest clean seam. During a burst, only the latest destination survives.
    if(r.to===to&&r.settling===settling)return;
    r.from=r.progress;r.to=to;r.started=performance.now();r.ms=Math.max(50,Math.min(settling?145:Infinity,Math.abs(to-r.progress)*r.normalMs));r.settling=settling;
 };
 const begin=(target:InkTarget,catchUp=false)=>{
   if(reduceNow.current||sameRect(stable.current.rect,target.rect)){commit(target);return}
   const S=stable.current,T=target,dir=Math.sign(T.rect.y-S.rect.y)||1;
   const origin=dir>0?S.shape:[...S.shape].reverse(),dest=dir>0?T.shape:[...T.shape].reverse(),a=origin.at(-1)!,b=dest[0],dy=b.y-a.y;
   const rail=Math.min((svg.current?.clientWidth??T.rect.width+T.rect.x)-5,Math.max(a.x,b.x)+3.4+T.seed*4.2),link=[a];
   const mid=P(rail,(a.y+b.y)/2);const c1=P(a.x,a.y+dy*.19),c2=P(rail,mid.y-dy*.16),c3=P(rail,mid.y+dy*.16),c4=P(b.x,b.y-dy*.19);
   for(let j=1;j<=24;j++)link.push(cubic(a,c1,c2,mid,j/24));for(let j=1;j<=24;j++)link.push(cubic(mid,c3,c4,b,j/24));
   const A=arc(origin),C=arc(link),B=arc(dest),route=arc([...origin,...link.slice(1),...dest.slice(1)]);
   const ms=Math.min(catchUp?265:445,305+Math.abs(dy)*.37);
   priorFill.current?.setAttribute('d',strokeD(S.shape)+' Z');nextFill.current?.setAttribute('d',strokeD(T.shape)+' Z');
   if(svg.current){svg.current.dataset.travelDuration=String(ms);svg.current.dataset.routeLength=String(route.length);svg.current.dataset.routeRuns=String(Number(svg.current.dataset.routeRuns||0)+1)}
   run.current={start:S,end:T,origin,destination:dest,route,oldLength:A.length,bridgeLength:C.length,newLength:B.length,normalMs:ms,progress:0,from:0,to:1,started:performance.now(),ms,settling:false};
   paint(origin,1,0,true,true);
   const tick=(ts:number)=>{
      const r=run.current;if(!r){raf.current=0;return}
      if(reduceNow.current){cancel();commit(latest.current);return}
      const f=clamp01((ts-r.started)/r.ms),q=lerp(r.from,r.to,smooth(f));r.progress=q;
      const length=lerp(r.oldLength,r.newLength,q),head=lerp(r.oldLength,r.route.length,q),tail=head-length;
      const consumed=clamp01(tail/r.oldLength),drawn=clamp01((head-r.oldLength-r.bridgeLength)/r.newLength);
      paint(arcWindow(r.route,tail,head),1-smooth(consumed/.47),smooth((drawn-.19)/.72),true,r.to>r.from);
      if(f<1){raf.current=requestAnimationFrame(tick);return}
      const settled=r.to<.5?r.start:r.end;run.current=null;raf.current=0;commit(settled);
      // Once a clean seam is reached, go directly to the latest target.
      if(!sameRect(settled.rect,latest.current.rect))begin(latest.current,true);
   };raf.current=requestAnimationFrame(tick)
 };
 useLayoutEffect(()=>{
    let T:InkTarget;const prev=latest.current;
    if(!mounted.current){mounted.current=true;T=initial.current;commit(T);return}
    const changed=targetKey!==previousKey.current;
    if(changed){previousKey.current=targetKey;if(variation){seed.current=newInkSeed(seed.current,'selection:'+targetKey,++sequence.current,rowSeeds.current.get(targetKey));rowSeeds.current.set(targetKey,seed.current);if(rowSeeds.current.size>48)rowSeeds.current.delete(rowSeeds.current.keys().next().value!)}}
    if(!changed&&sameRect(prev.rect,pos)){T=prev}
    else{T={rect:pos,shape:variation?variedOutline(pos,seed.current):outline(pos),seed:seed.current}}
    latest.current=T;
    if(!changed&&!sameRect(prev.rect,pos)){cancel();commit(T);return}
    if(reduced){cancel();commit(T);return}
    const r=run.current;
    if(!r){if(!sameRect(stable.current.rect,T.rect))begin(T);else if(stable.current!==T)commit(T);return}
    if(sameRect(T.rect,r.end.rect)){latest.current=r.end;retween(r,1,r.settling);return}
    if(sameRect(T.rect,r.start.rect)){latest.current=r.start;retween(r,0,true);return}
    if(!r.settling)retween(r,r.progress<.5?0:1,true);
    // Existing route is immutable until its endpoint. Unrelated clicks
    // only replace latest.current, never append, restart or enqueue.
 },[pos,targetKey,variation,reduced]);
 useLayoutEffect(()=>()=>{cancel();mounted.current=false},[]);
 return <svg className="unwind-ink material-rope" ref={svg} aria-hidden="true"><path ref={priorFill} fill="var(--selected-paper)" opacity="0"/><path ref={nextFill} fill="var(--selected-paper)" opacity="0"/><path ref={trace} className="unwind-stroke" fill="none" stroke="var(--ink)" strokeWidth="1.55" strokeLinecap="round" strokeLinejoin="round"/><circle ref={nib} r="2.4" fill="var(--accent)" opacity="0"/></svg>
}
type SendOrigin={x:number;y:number};
const motionDisabled=()=>motionPreference==='none'||runtimeLimited||weakDevice||matchMedia('(prefers-reduced-motion: reduce)').matches;
function travelMessage(origin:SendOrigin,id:string,host:HTMLDivElement){
 if(motionDisabled())return ()=>{};const frameStart=performance.now();let cancelled=false;let frame=0;let ghost:HTMLElement|null=null;let target:HTMLElement|null=null;
 const media=matchMedia('(prefers-reduced-motion: reduce)');const cancel=()=>{cancelled=true;cancelAnimationFrame(frame);target?.classList.remove('ink-in-flight');ghost?.getAnimations({subtree:true}).forEach(a=>a.cancel());ghost?.remove();host.removeEventListener('scroll',cancel);window.removeEventListener('resize',cancel);window.removeEventListener('lanpeer:motion-pref',cancel);window.removeEventListener('lanpeer:motion-budget',cancel);window.removeEventListener('pointerdown',cancel,true);document.removeEventListener('visibilitychange',cancel);media.removeEventListener('change',cancel);};
 window.addEventListener('resize',cancel);window.addEventListener('lanpeer:motion-pref',cancel);window.addEventListener('lanpeer:motion-budget',cancel);window.addEventListener('pointerdown',cancel,true);document.addEventListener('visibilitychange',cancel);media.addEventListener('change',cancel);
 const find=()=>{
   if(cancelled||motionDisabled()||!host.isConnected){cancel();return}
   target=host.querySelector<HTMLElement>('.fresh-bubble[data-message-id="'+CSS.escape(id)+'"]');
   if(!target){if(performance.now()-frameStart<320)frame=requestAnimationFrame(find);else cancel();return}
   const row=target;
   // Wait for the virtual row to settle and scroll to its final position.
   frame=requestAnimationFrame(()=>{frame=requestAnimationFrame(()=>{
      if(cancelled||motionDisabled()||!row.isConnected){cancel();return}
      const dst=row.getBoundingClientRect();const bounds=host.getBoundingClientRect();
      if(!dst.width||dst.bottom>bounds.bottom||dst.top<bounds.top){cancel();return}
      try{const copy=row.cloneNode(true) as HTMLElement;ghost=copy;host.addEventListener('scroll',cancel,{passive:true});
      copy.className='bubble ink-flight';
      copy.removeAttribute('data-message-id');copy.setAttribute('aria-hidden','true');copy.inert=true;
      Object.assign(copy.style,{left:dst.x+'px',top:dst.y+'px',width:dst.width+'px',height:dst.height+'px'});
      document.body.append(copy);row.classList.add('ink-in-flight');
      const dx=Math.max(-dst.x+9,Math.min(innerWidth-dst.right-9,origin.x-dst.x));
      const ty=origin.y-dst.y;
      const anim=copy.animate([{transform:`translate3d(${dx}px,${ty}px,0)`},{transform:'translate3d(0,0,0)'}],{duration:310,easing:'cubic-bezier(.23,.75,.23,1)',fill:'both'});
      const stroke=copy.querySelector<SVGPathElement>('.ink-stroke');
      if(stroke){const len=stroke.getTotalLength();const sample=Array.from({length:300},(_,i)=>{const p=stroke.getPointAtLength(len*i/300);return P(p.x*dst.width/100,p.y*dst.height/100)});
        let seam=0;for(let i=1;i<sample.length;i++)if(Math.hypot(sample[i].x-dst.width*.97,sample[i].y-dst.height*.5)<Math.hypot(sample[seam].x-dst.width*.97,sample[seam].y-dst.height*.5))seam=i;
        const dest=[...sample.slice(seam),...sample.slice(0,seam),sample[seam]],B=ropeModel(dest,100);
        const H=ropeModel(hairpin({x:0,y:0,width:dst.width,height:Math.max(26,dst.height*.52)}),100);
        const begin=performance.now(),len0=B.length,c=B.center;
        const tick=(ts:number)=>{if(cancelled||!copy.isConnected)return;const f=clamp01((ts-begin)/290);const pts=blendRope(H,B,smooth(f),c,len0);stroke.setAttribute('d',strokeD(pts.map(p=>P(p.x/dst.width*100,p.y/dst.height*100))));if(f<1)frame=requestAnimationFrame(tick);else stroke.setAttribute('d',strokeD(dest.map(p=>P(p.x/dst.width*100,p.y/dst.height*100))))};tick(begin);
      }
      const originalFill=copy.querySelector<SVGPathElement>('.ink-fill');
      if(stroke){stroke.setAttribute('pathLength','1');stroke.style.strokeDasharray='1 1';stroke.animate([{strokeDasharray:'.14 1',strokeDashoffset:'-.17'},{strokeDasharray:'1 1',strokeDashoffset:'0'}],{duration:440,easing:'cubic-bezier(.22,.62,.24,1)',fill:'both'})}
      if(originalFill)originalFill.style.fill='var(--paper)';
      const text=copy.querySelector<HTMLElement>('p');if(text)text.style.color='var(--ink)';
      // A paper/dark ink layer shares the same clipping geometry as its white text,
      // so the type always remains readable as the interior is inked in.
      const layer=document.createElement('div');layer.className='ink-coat';layer.setAttribute('aria-hidden','true');
      const art=copy.querySelector('svg.ink-outline')?.cloneNode(true) as SVGElement|undefined;
      if(art){art.querySelector('.ink-stroke')?.remove();const f=art.querySelector<SVGPathElement>('.ink-fill');if(f)f.style.fill='var(--out-ink)';layer.append(art)}
      if(text){const copy=text.cloneNode(true) as HTMLElement;copy.style.color='var(--paper)';layer.append(copy)}
      copy.append(layer);
      layer.animate([{clipPath:'inset(0 100% 0 0)'},{clipPath:'inset(0 0% 0 0)'}],{delay:175,duration:131,easing:'cubic-bezier(.33,.65,.25,1)',fill:'both'});
      const done=cancel;
      anim.finished.then(done,done);
      }catch{cancel()}
   })});
 };
 frame=requestAnimationFrame(find);return cancel;
}


function Empty({icon,heading,description,children}:{icon:ReactNode;heading:string;description:string;children?:ReactNode}){return <div className="empty"><div className="empty-icon">{icon}</div><h2>{heading}</h2><p>{description}</p>{children}</div>}
function useAction(){const [toast,setToast]=useState('');const [working,setWorking]=useState(false);const refresh=useData(s=>s.refresh);const run=useCallback(async<T,>(fn:()=>Promise<T>):Promise<T|undefined>=>{setWorking(true);try{const result=await fn();await refresh();return result}catch(e){setToast(String(e));return undefined}finally{setWorking(false)}},[refresh]);useEffect(()=>{if(toast){const timer=setTimeout(()=>setToast(''),6500);return()=>clearTimeout(timer)}},[toast]);return {toast,setToast,working,run}}
function TitleBar({page,navigate,pending,report}:{page:Page;navigate:(p:Page)=>void;pending:number;report?:(message:string)=>void}){const chrome=useWindowChrome(report);return <header className="titlebar" onMouseDown={chrome.drag}><div className="brand"><BrandMark/><strong>LanPeer</strong></div><div className="title-drag"/><Nav page={page} navigate={navigate} pending={pending}/><div className="title-drag"/>{chrome.desktop&&<div className="window-controls"><IconButton title="最小化" onClick={chrome.minimize}><Minus size={17}/></IconButton><IconButton title="最大化 / 还原" onClick={()=>void chrome.toggleMaximize()}>{chrome.maximized?<Copy size={15}/>:<Square size={15}/>}</IconButton><IconButton title="关闭窗口" className="window-close" onClick={chrome.close}><X size={18}/></IconButton></div>}</header>}
export function App(){
  const snapshot=useData(s=>s.snapshot);const nearby=useData(s=>s.nearby);const error=useData(s=>s.error);const refresh=useData(s=>s.refresh);const refreshDevices=useData(s=>s.refreshDevices);
  const [page,setPage]=useState<Page>('chats');const [selected,setSelected]=useState<string|null>(null);const [recentSelection,setRecentSelection]=useState<string|null>(null);const [listSearch,setListSearch]=useState('');const [filter,setFilter]=useState<'all'|'device'|'group'>('all');
  const [dialog,setDialog]=useState<'pair'|'legacy-pair'|'group'|'multi'|'new'|null>(null);
  const multiBack=useRef<(()=>void)|null>(null);
  const closeMulti=useCallback(()=>{
    setDialog(null);
    if(window.history.state?.lanpeerMulti){expectedPop.current=true;window.history.back()}
  },[]);
  const pairing=usePairingController();
  const pairDialogOpen=dialog==='pair'||dialog==='legacy-pair';
  const pairDialogRef=useRef(pairDialogOpen);pairDialogRef.current=pairDialogOpen;
  const pairAfterPop=useRef<(()=>void)|null>(null);const pairBack=useRef<()=>void>(()=>{});
  const surfacedRequests=useRef(new Set<string>());
  const endPair=(after?:()=>void)=>{setDialog(null);if(window.history.state?.lanpeerPair){pairAfterPop.current=after||(()=>{});window.history.back()}else after?.()};
  const dismissPair=async()=>{if(dialog==='legacy-pair'){endPair();return}if(await pairing.dismiss())endPair();else if(!window.history.state?.lanpeerPair)window.history.pushState({...window.history.state,lanpeerPair:true},'')};
  pairBack.current=()=>void dismissPair();
  useEffect(()=>{if(pairDialogOpen&&!window.history.state?.lanpeerPair&&!pairAfterPop.current)window.history.pushState({...window.history.state,lanpeerPair:true},'')},[pairDialogOpen]);
  const action=useAction();const reduced=useReducedMotion();const listInput=useRef<HTMLInputElement>(null);const listRef=useRef<HTMLDivElement>(null);
  const [compactLayout,setCompactLayout]=useState(()=>matchMedia('(max-width:699px)').matches);const [compactOpen,setCompactOpen]=useState(false);const compactOpenRef=useRef(false);
  const selectedRef=useRef(selected);selectedRef.current=selected;const closeTimer=useRef<ReturnType<typeof setTimeout>|null>(null);const expectedPop=useRef(false);
  const setChatOpen=(value:boolean)=>{compactOpenRef.current=value;setCompactOpen(value)};
  const cancelClose=()=>{if(closeTimer.current){clearTimeout(closeTimer.current);closeTimer.current=null}};
  const ensureHistoryEntry=()=>{if(!window.history.state?.lanpeerChat)window.history.pushState({lanpeerChat:true},'')};
  useEffect(()=>{const media=matchMedia('(max-width:699px)');const update=()=>{setCompactLayout(media.matches);if(media.matches&&selectedRef.current){cancelClose();ensureHistoryEntry();setChatOpen(true)}else if(!media.matches){cancelClose();setChatOpen(false)}};media.addEventListener('change',update);return()=>{media.removeEventListener('change',update);cancelClose()}},[]);
  useEffect(()=>{document.documentElement.dataset.motion=reduced?'limited':'full'},[reduced]);
  useEffect(()=>{void refresh();void refreshDevices();const a=setInterval(()=>void refresh(),1000);const b=setInterval(()=>void refreshDevices(),4000);return()=>{clearInterval(a);clearInterval(b)}},[refresh,refreshDevices]);
  // A newly paired peer is reachable from Devices even before its first message exists.
  const allChats=[...snapshot.conversations,...snapshot.peers.filter(p=>p.trusted&&!snapshot.conversations.some(c=>c.id===p.id)).map(p=>({id:p.id,title:p.name,group:false,last:'',updated:0}))];
  const quick=useQuickDrop(page==='chats',allChats,snapshot,action.setToast);
  const conversation=allChats.find(x=>x.id===selected);
  const narrow=()=>matchMedia('(max-width:699px)').matches;
  const closeChat=useCallback((fromHistory=false)=>{cancelClose();setChatOpen(false);if(!fromHistory&&window.history.state?.lanpeerChat){expectedPop.current=true;window.history.back()}if(reduced){setSelected(null)}else{closeTimer.current=setTimeout(()=>{if(!compactOpenRef.current)setSelected(null);closeTimer.current=null},218)}},[reduced]);
  const choose=(id:string)=>{watchMotionBudget();cancelClose();setSelected(id);setRecentSelection(id);setPage('chats');setDialog(null);if(narrow()){ensureHistoryEntry();setChatOpen(true)}};
  const back=()=>{watchMotionBudget();if(narrow())closeChat();else setSelected(null)};
  const navigate=(id:Page)=>{if(id!==page){watchMotionBudget();if(narrow()&&compactOpenRef.current)closeChat();setPage(id)}};
  useEffect(()=>{const onPop=()=>{if(multiBack.current&&!window.history.state?.lanpeerMulti){multiBack.current();return}if(pairAfterPop.current){const after=pairAfterPop.current;pairAfterPop.current=null;after();return}if(pairDialogRef.current&&!window.history.state?.lanpeerPair){pairBack.current();return}if(expectedPop.current){expectedPop.current=false;if(compactOpenRef.current)ensureHistoryEntry();return}if(compactOpenRef.current)closeChat(true)};window.addEventListener('popstate',onPop);return()=>window.removeEventListener('popstate',onPop)},[closeChat]);
  const showPair=(device?:Discovery)=>{pairing.reset();setDialog('pair');if(device)void pairing.start({expectedId:device.id,address:device.address,port:device.port,name:device.name})};
  const openRequest=(session:PairSession)=>{surfacedRequests.current.add(session.id);pairing.open(session);setDialog('pair')};
  const lastWaiting=useRef(new Set<string>());
  useEffect(()=>{
    const waiting=lastWaiting.current;
    for(const session of pairing.sessions){
      if(session.status==='waiting'&&session.id!==pairing.selectedId)waiting.add(session.id);
      if(pairActive(session)||!waiting.delete(session.id)||session.id===pairing.selectedId)continue;
      const result={paired:'配对成功',rejected:'配对被拒绝',failed:'配对失败，请重试',expired:'配对已超时'}[session.status as 'paired'|'rejected'|'failed'|'expired'];
      if(result)action.setToast((session.peerName||'对方设备')+' · '+result);
    }
    for(const id of waiting)if(!pairing.sessions.some(s=>s.id===id))waiting.delete(id);
  },[pairing.sessions,pairing.selectedId,action.setToast]);
  const notices=pairing.sessions.filter(s=>pairActive(s)&&s.id!==pairing.selectedId);
  const notice=notices.find(s=>s.incoming&&s.status==='compare')??notices[0];
  // Surface incoming requests on any page without interrupting typing or another dialog.
  useEffect(()=>{
    if(dialog||pairAfterPop.current||document.querySelector('[role="dialog"]')||document.activeElement?.matches('input,textarea,[contenteditable="true"]'))return;
    const request=pairing.sessions.find(s=>s.incoming&&s.status==='compare'&&!surfacedRequests.current.has(s.id));
    if(request){openRequest(request)}
    if(surfacedRequests.current.size>64){surfacedRequests.current=new Set(pairing.sessions.map(s=>s.id))}
  },[pairing.sessions,dialog]);
  const pairedSession=pairing.session;
  useEffect(()=>{
    if(dialog!=='pair'||pairedSession?.status!=='paired'||!snapshot.peers.some(p=>p.id===pairedSession.peerId&&p.trusted)||pairAfterPop.current)return;
    const id=pairedSession.peerId;pairing.reset();endPair(()=>choose(id));
  },[dialog,pairedSession,snapshot.peers]);
  useEffect(()=>{const handler=(e:globalThis.KeyboardEvent)=>{if(pairDialogRef.current||document.querySelector('[role="dialog"]'))return;if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='k'){e.preventDefault();setPage('chats');if(narrow()&&compactOpenRef.current)closeChat();requestAnimationFrame(()=>listInput.current?.focus())}else if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='n'){e.preventDefault();setDialog('new')} };window.addEventListener('keydown',handler);return()=>window.removeEventListener('keydown',handler)},[closeChat]);
  const chatList=allChats.filter(x=>(filter==='all'||(filter==='group')===x.group)&&(targetLabel(x,snapshot).toLowerCase().includes(listSearch.toLowerCase())||x.last.toLowerCase().includes(listSearch.toLowerCase())));
  const pending=snapshot.offers.filter(o=>o.status==='pending').length+snapshot.outbox.filter(o=>['queued','sending','paused'].includes(o.status)).length;
  const discovered=(id:string)=>nearby.some(d=>d.id===id);
  return <main className={'app-shell '+(native&&!android?'desktop-platform':'')}>
    <TitleBar page={page} navigate={navigate} pending={pending} report={action.setToast}/>
    {!native&&<div className="preview-banner"><AlertCircle size={13}/>界面预览 · 本地通信未连接</div>}
    {notice&&!pairDialogOpen&&<PairNotice session={notice} count={notices.length} onOpen={()=>openRequest(notice)}/>}
    <div className={'main-grid '+(compactOpen&&conversation&&page==='chats'?'chat-open':'')}>
      <Nav page={page} navigate={navigate} pending={pending} compact inactive={compactLayout&&compactOpen&&page==='chats'}/>
      {page==='chats' ? <>
        <aside className="conversation-pane" inert={compactLayout&&compactOpen}>
          <div className="list-header"><div><h1>消息</h1><span className="list-subtitle"><span className="presence-inline seen"/> {snapshot.id?'附近发现 '+nearby.filter(d=>snapshot.peers.some(p=>p.id===d.id&&p.trusted)).length+' 台已配对设备':'仅局域网'}</span><InkLine className="header-ink"/></div><div className="list-actions"><IconButton title="搜索会话" onClick={()=>listInput.current?.focus()}><Search size={23}/></IconButton><IconButton title="新建聊天" onClick={()=>setDialog('new')}><Plus size={25}/></IconButton></div></div>
          <div className="list-controls"><label className="search-box"><Search size={18}/><input ref={listInput} value={listSearch} onChange={e=>setListSearch(e.target.value)} placeholder="搜索会话" aria-label="搜索会话"/>{listSearch?<IconButton title="清除搜索" onClick={()=>setListSearch('')}><X size={15}/></IconButton>:<kbd>Ctrl K</kbd>}</label>
          <div className="filter-strip" role="group" aria-label="会话类型">{([['all','全部'],['device','设备'],['group','群聊']] as const).map(([id,label])=><button type="button" key={id} aria-pressed={filter===id} onClick={()=>setFilter(id)} className={filter===id?'selected':''}>{filter===id&&<motion.span className="filter-fill" layoutId="chat-filter" transition={reduced?{duration:0}:flow}/>}<span>{label}</span></button>)}</div></div>
          <div className="chat-list" ref={listRef}><ConversationOutline activeId={selected||recentSelection} listRef={listRef} revision={chatList.map(c=>c.id).join('|')}/>
            {chatList.map(c=>{
              const highlighted=quick.hover===c.id;
              const name=targetLabel(c,snapshot);
              return <button type="button" data-chat-id={c.id} key={c.id} onClick={()=>choose(c.id)}
                className={'conversation-item '+((selected===c.id||(!selected&&recentSelection===c.id))?'selected':'')+(highlighted?' drop-target':'')}
                aria-pressed={selected===c.id} title={android?undefined:'拖到此处发送给 '+name}>
                <span className="avatar-wrap"><Avatar name={c.title} id={c.id} group={c.group} size={52}/>{!c.group&&<i className={'presence-dot '+(discovered(c.id)?'seen':'unseen')} title={discovered(c.id)?'附近发现':'未发现广播'}/>}</span>
                <div className="conversation-text"><strong>{name}</strong><span>{highlighted?(quick.confirm?'松开后确认发送':'松开发送到此会话'):c.last||'开始聊天'}</span></div>
                <span className="conversation-time">{highlighted?<Send size={18}/>:chatDate(c.updated)}</span>
              </button>
            })}
            {chatList.length===0&&<div className="list-empty"><div className="empty-art"><MessageCircle size={38} strokeWidth={1.5}/><span><Plus size={16}/></span></div><h2>{listSearch?'未找到会话':filter==='group'?'还没有群聊':filter==='device'?'还没有设备会话':'开始第一段对话'}</h2><p>{listSearch?'尝试其他名称或关键词。':'连接身边的设备，随时收发消息和文件。'}</p>{!listSearch&&<button className="primary" onClick={()=>filter==='group'?setDialog('group'):showPair()}>{filter==='group'?<Users size={17}/>:<UserRoundPlus size={17}/>} {filter==='group'?'创建群聊':'连接设备'}</button>}{!listSearch&&filter!=='group'&&<button className="text-button" onClick={()=>navigate('devices')}>查看附近设备 <ChevronRight size={16}/></button>}</div>}
          </div>
          <div className="local-status"><LockKeyhole size={15}/><span>消息仅保存在参与设备上</span></div>
          <button className="new-chat-fab" aria-label="新建聊天" title="新建聊天" onClick={()=>setDialog('new')}><MessageSquarePlus size={23}/></button>
        </aside>
        <section className="content chat-content" inert={compactLayout&&!compactOpen}>
          {conversation?<div key={conversation.id} className="chat-stage"><Chat active={!compactLayout||compactOpen} preview={quick.preview} dragging={quick.hover==='@preview'} conversation={conversation} snapshot={snapshot} onBack={back} onMulti={()=>setDialog('multi')} report={action.setToast}/></div>:<div className="welcome" key="welcome"><div className="welcome-illustration"><span className="welcome-node left"><Monitor size={33} strokeWidth={1.5}/></span><span className="welcome-link"><span/><LockKeyhole size={17}/><span/></span><span className="welcome-node right"><MonitorSmartphone size={34} strokeWidth={1.5}/></span></div><h1>{allChats.length?'选择一个会话':'和身边的设备聊起来'}</h1><p>{allChats.length?'从左侧选择设备或群聊，继续你的对话。':'不用账号，也不需要服务器。连接可信设备后，即可直接聊天和共享文件。'}</p><button className="primary" onClick={()=>allChats.length?setDialog('new'):showPair()}><Plus size={18}/>{allChats.length?'新建聊天':'连接设备'}</button><span className="welcome-security"><ShieldCheck size={16}/> 私密通信 · 不经云端</span></div>}
        </section>
      </>:<section className="content full-page"><div key={page} className="page-container">
        {page==='devices'&&<Devices snapshot={snapshot} onPair={showPair} onChat={choose} onSettings={()=>navigate('settings')} report={action.setToast}/>}
        {page==='transfers'&&<Transfers snapshot={snapshot} report={action.setToast}/>}
        {page==='settings'&&<SettingsPage snapshot={snapshot} report={action.setToast}/>}
      </div></section>}
    </div>
    {quick.confirmation}
    {error&&<div className="runtime-error"><AlertCircle size={15}/>本地服务连接失败：{error}</div>}
    <AnimatePresence>{action.toast&&<motion.div role="alert" className="toast" initial={{opacity:0,y:12}} animate={{opacity:1,y:0}} exit={{opacity:0}} transition={reduced?{duration:0}:flow}><Info size={18}/>{action.toast}<IconButton title="关闭提示" onClick={()=>action.setToast('')}><X size={16}/></IconButton></motion.div>}</AnimatePresence>
    {dialog==='new'&&<Modal title="新建聊天" description="选择一台设备、创建群聊，或连接新的设备。" onClose={()=>setDialog(null)}><div className="action-list"><button onClick={()=>showPair()}><span className="action-icon"><UserRoundPlus size={22}/></span><span><strong>连接新设备</strong><small>查找附近设备，核对六位数字</small></span><ChevronRight size={18}/></button><button onClick={()=>setDialog('group')}><span className="action-icon"><Users size={22}/></span><span><strong>新建群聊</strong><small>和多台设备共同聊天</small></span><ChevronRight size={18}/></button><button onClick={()=>setDialog('multi')}><span className="action-icon"><Send size={21}/></span><span><strong>发送至多个设备</strong><small>分别发送独立消息</small></span><ChevronRight size={18}/></button></div>{snapshot.peers.some(p=>p.trusted)&&<><div className="section-row"><h2>可信设备</h2></div><div className="action-list">{snapshot.peers.filter(p=>p.trusted).map(p=><button key={p.id} onClick={()=>choose(p.id)}><Avatar id={p.id} name={p.name} size={40}/><span><strong>{peerLabel(p.id,snapshot)}</strong><small>{discovered(p.id)?'附近发现':'未发现广播'}</small></span><ChevronRight size={18}/></button>)}</div></>}</Modal>}
    {dialog==='pair'&&<Modal title={pairing.selectedId||pairing.starting?'安全配对':'连接设备'} description={pairing.selectedId||pairing.starting?'双方核对同一组数字后，即可开始发送消息和文件。':'在另一台设备打开 LanPeer，选择设备即可连接。'} onClose={()=>void dismissPair()}>
      {pairing.selectedId||pairing.starting?<PairSessionBody controller={pairing} onClose={()=>void dismissPair()}/>:<NearbyPairing controller={pairing} onLegacy={()=>setDialog('legacy-pair')} onChat={id=>{pairing.reset();endPair(()=>choose(id))}}/>}
    </Modal>}
    {dialog==='legacy-pair'&&<PairDialog initialIp="" onClose={()=>endPair()} onPaired={id=>endPair(()=>choose(id))}/>}
    {dialog==='group'&&<GroupDialog snapshot={snapshot} onClose={()=>setDialog(null)} onCreated={id=>{setDialog(null);choose(id)}}/>}
    {dialog==='multi'&&<MultiDialog snapshot={snapshot} back={multiBack} onClose={closeMulti} report={action.setToast}/>}
  </main>
}
function PairDialog({initialIp,onClose,onPaired}:{initialIp:string;onClose:()=>void;onPaired:(id:string)=>void}){
  const ownId=useData(s=>s.snapshot.id);const [own,setOwn]=useState('');const [addresses,setAddresses]=useState<string[]>([]);const [code,setCode]=useState('');const [ip,setIp]=useState(initialIp);const [preview,setPreview]=useState<PairPreview|null>(null);const [compared,setCompared]=useState(false);const {run,working,toast,setToast}=useAction();
  useEffect(()=>{if(native){void call<string>('pairing_code').then(setOwn).catch(e=>setToast(String(e)));void call<string[]>('local_addresses').then(setAddresses).catch(()=>{})}},[setToast]);
  const invalid=()=>{setPreview(null);setCompared(false)};
  return <Modal title="旧版手动配对" description="仅用于不支持六位数字配对的旧版本。双方必须独立核对完整设备指纹。" onClose={onClose} wide>
    <section className="pair-own"><div className="section-row"><h3><span className="step-number">1</span> 分享本机配对码</h3><button className="text-button" onClick={()=>{if(own)void navigator.clipboard.writeText(own).catch(()=>setToast('请手动复制文本框内容'))}}><Copy size={15}/>复制</button></div><textarea readOnly value={own||'安装版启动后生成'} rows={3} onFocus={e=>e.target.select()}/><small>本机局域网 IP：{addresses.join(" · ")||"未检测到私有 IPv4 地址"}</small><small>请通过可信方式交给另一台设备，并在对方也执行配对。</small>{ownId&&<details className="identity-details"><summary>查看本机完整指纹</summary><code>{ownId.match(/.{1,8}/g)?.join(" ")}</code></details>}</section>
    <div className="section-row pair-step"><h3><span className="step-number">2</span> 输入对方信息</h3></div><label className="field">对方配对码<textarea rows={3} value={code} onChange={e=>{setCode(e.target.value);invalid()}} placeholder="LP1.…"/></label>
    <label className="field">对方局域网 IP<input value={ip} onChange={e=>{setIp(e.target.value);invalid()}} placeholder="192.168.1.20 / 100.64.x.x"/></label>
    {preview&&<div className="verify-card"><ShieldCheck size={24}/><div><strong>{preview.name}</strong><small>{preview.address}</small><code>{preview.id.match(/.{1,8}/g)?.join(' ')}</code><label className="check-label"><input type="checkbox" checked={compared} onChange={e=>setCompared(e.target.checked)}/>已从对方设备独立核对完整指纹</label></div></div>}
    {toast&&<div className="inline-error">{toast}</div>}<div className="dialog-footer"><button className="secondary" onClick={onClose}>取消</button>{preview?<button className="primary" disabled={!compared||working} onClick={async()=>{const p=await run(()=>call<{id:string}>('confirm_pair',{code:code.trim(),ip:ip.trim(),confirmedId:preview.id}));if(p)onPaired(p.id)}}>确认配对</button>:<button className="primary" disabled={!native||working||!code||!ip} onClick={async()=>{const p=await run(()=>call<PairPreview>('pairing_preview',{code:code.trim(),ip:ip.trim()}));if(p)setPreview(p)}}>检查对方身份</button>}</div>
  </Modal>
}
function GroupDialog({snapshot,onClose,onCreated}:{snapshot:Snapshot;onClose:()=>void;onCreated:(id:string)=>void}){
  const [title,setTitle]=useState('');const [members,setMembers]=useState<string[]>([]);const {run,working,toast}=useAction();
  return <Modal title="新建群聊" description="选择可信设备组成群聊。成员需要相互配对，创建后名单固定。" onClose={onClose}><label className="field">群名称<input value={title} onChange={e=>setTitle(e.target.value)} placeholder="例如：我的设备"/></label><div className="section-row"><h2>选择成员</h2><span className="muted">{members.length} 台已选</span></div><div className="pick-list">{snapshot.peers.filter(p=>p.trusted).map(p=><label key={p.id} className="pick-row"><Avatar id={p.id} name={p.name} size={32}/><span>{peerLabel(p.id,snapshot)}<small>{p.address}</small></span><input type="checkbox" checked={members.includes(p.id)} onChange={e=>setMembers(v=>e.target.checked?[...v,p.id]:v.filter(x=>x!==p.id))}/></label>)}{!snapshot.peers.some(p=>p.trusted)&&<p className="muted">请先配对其他设备。</p>}</div>{toast&&<div className="inline-error">{toast}</div>}<div className="dialog-footer"><button className="secondary" onClick={onClose}>取消</button><button className="primary" disabled={!title.trim()||!members.length||working||!native} onClick={async()=>{const id=await run(()=>call<string>('create_group',{title,members}));if(id)onCreated(id)}}>创建群聊</button></div></Modal>
}
function MultiDialog({snapshot,onClose,report,back}:{back:React.RefObject<(()=>void)|null>;snapshot:Snapshot;onClose:()=>void;report:(s:string)=>void}){
  const [targets,setTargets]=useState<string[]>([]);
  const [text,setText]=useState(''), [paths,setPaths]=useState<string[]>([]);
  const [keep,setKeep]=useState(true), [completed,setCompleted]=useState<number|null>(null);
  const busy=completed!==null;
  const submitted=useRef(false), stopped=useRef(false);
  const refresh=useData(s=>s.refresh);
  const expected=targets.length*(paths.length+(text.trim()?1:0));
  const trusted=snapshot.peers.filter(p=>p.trusted);
  const valid=targets.every(id=>trusted.some(p=>p.id===id));
  useLayoutEffect(()=>{
    stopped.current=false;
    if(android||matchMedia('(max-width:699px)').matches){
      if(!window.history.state?.lanpeerMulti)window.history.pushState({...window.history.state,lanpeerMulti:true},'');
      back.current=()=>{stopped.current=true;onClose()};
    }
    return ()=>{stopped.current=true;back.current=null};
  },[back,onClose]);
  const close=()=>{stopped.current=true;onClose()};
  const pick=async()=>{
    try{
      const files=await open({multiple:true});
      if(files&&!submitted.current&&!stopped.current)setPaths(Array.isArray(files)?files:[files]);
    }catch(e){report(String(e))}
  };
  const send=async()=>{
    if(!expected||!valid||submitted.current||stopped.current)return;
    submitted.current=true;
    setCompleted(0);
    let sent=0,attempted=0,firstFailure='';
    const submit=async(command:string,args:Record<string,unknown>)=>{
      attempted++;
      try{await call(command,args);sent++}
      catch(e){firstFailure ||= String(e)}
      if(!stopped.current)setCompleted(attempted);
    };
    // Check before every IPC. A command accepted by the core may already be delivered.
    for(const conversation of targets){
      if(stopped.current)break;
      if(text.trim())await submit('send_text',{conversation,text});
      for(const path of paths){
        if(stopped.current)break;
        await submit('send_file',{conversation,path,keepCopy:keep});
      }
    }
    const failed=firstFailure?'，失败 '+(attempted-sent)+' 项 · '+firstFailure:'';
    report((stopped.current?'已停止后续提交，':'')+'已加入 '+sent+'/'+expected+' 个独立发送任务'+failed);
    if(!stopped.current)onClose();
    void refresh();
  };
  return <Modal title="发送至多个设备" description="每台设备收到独立私聊消息，不创建群组。" onClose={close}>
    <textarea rows={3} disabled={busy} value={text} placeholder="发送消息" onChange={e=>setText(e.target.value)}/>
    <div className="section-row">
      <button className="secondary" disabled={!native||busy} onClick={()=>void pick()}><Paperclip size={17}/>选择文件</button>
      <label className="check-label"><input type="checkbox" checked={keep} disabled={android||busy} onChange={e=>setKeep(e.target.checked)}/>{android?"Android 文档保留副本":"保留副本"}</label>
    </div>
    {paths.length>0&&<p className="muted">已选择 {paths.length} 个文件 <button className="text-button" disabled={busy} onClick={()=>setPaths([])}>清除</button></p>}
    <div className="pick-list">{trusted.map(p=><label className="pick-row" key={p.id}>
      <Avatar id={p.id} name={p.name} size={30}/><span>{peerLabel(p.id,snapshot)}</span>
      <input type="checkbox" disabled={busy} checked={targets.includes(p.id)} onChange={e=>setTargets(t=>e.target.checked?[...t,p.id]:t.filter(x=>x!==p.id))}/>
    </label>)}</div>
    {!trusted.length&&<p className="muted">请先连接可信设备。</p>}
    {!valid&&!busy&&<button className="text-button" onClick={()=>setTargets(t=>t.filter(id=>trusted.some(p=>p.id===id)))}>移除已撤销信任的设备</button>}
    {busy&&<p role="status" className="muted">已处理 {completed}/{expected} 项。关闭后停止剩余任务，正在提交和已入队的任务会继续。</p>}
    <div className="dialog-footer"><button className="secondary" onClick={close}>{busy?'停止剩余':'取消'}</button>
      <button className="primary" disabled={!native||!expected||!valid||busy} onClick={()=>void send()}>加入发送队列</button></div>
  </Modal>
}
function Chat({active,conversation,snapshot,onBack,onMulti,report,preview,dragging}:{preview:Preview;dragging:boolean;active:boolean;conversation:Conversation;snapshot:Snapshot;onBack:()=>void;onMulti:()=>void;report:(s:string)=>void}){
  const flightCancel=useRef<(()=>void)|null>(null);const activeRef=useRef(active);activeRef.current=active;useEffect(()=>{activeRef.current=active;if(!active)flightCancel.current?.();return()=>{activeRef.current=false;flightCancel.current?.()}},[active,conversation.id]);
  const [draft,setDraft]=useState(()=>draftCache.get(conversation.id)||'');const [pendingFiles,setPendingFiles]=useState<PendingAttachment[]>([]);const pendingRef=useRef(pendingFiles);pendingRef.current=pendingFiles;const pasteBusy=useRef(false);const sendBusy=useRef(false);const [sendPulse,setSendPulse]=useState(0);const [freshMessage,setFreshMessage]=useState<string|null>(null);useEffect(()=>{if(!freshMessage)return;const timeout=setTimeout(()=>setFreshMessage(null),950);return()=>clearTimeout(timeout)},[freshMessage]);const [search,setSearch]=useState('');const [showSearch,setShowSearch]=useState(false);const [rows,setRows]=useState<MessageView[]>(()=>historyCache.get(conversation.id)||[]);
  const batch=useBatch(conversation.id);
  const [localLoading,setLoading]=useState(false);
  const loading=localLoading||Boolean(batch?.running);
  const [keep,setKeep]=useState(true);
  useLayoutEffect(()=>{
    if(!batch||batch.running||!active)return;
    const retry=takeFailed(conversation.id);
    if(retry){setPendingFiles(retry.remaining);setKeep(retry.keep)}
  },[batch,conversation.id,active]);
  const [hasMore,setHasMore]=useState(true);const [attachments,setAttachments]=useState(false);const [atBottom,setAtBottom]=useState(true);const textarea=useRef<HTMLTextAreaElement>(null);const searchInput=useRef<HTMLInputElement>(null);const nearby=useData(s=>s.nearby);const reduced=useReducedMotion();
  const [remove,setRemove]=useState<MessageView|null>(null);const [deleteOwned,setDeleteOwned]=useState(false);const [details,setDetails]=useState(false);const [avatarEdit,setAvatarEdit]=useState(false);const scroll=useRef<HTMLDivElement>(null);const loadingRef=useRef(false);
  const attachedRef=useRef(false);const stickToBottom=useRef(true);const currentQuery=useRef(search);currentQuery.current=search;const refresh=useData(s=>s.refresh);
  const expanded=useRef(false),windowRows=useRef(rows),revision=useRef(0);
  const group=snapshot.groups.find(g=>g.id===conversation.id);
  const forget=(ids:Set<string>)=>{
    // A snapshot taken before a delete must not restore the removed rows.
    revision.current++;loadingRef.current=false;
    const keepRow=(r:MessageView)=>!ids.has(r.message.id);
    windowRows.current=windowRows.current.filter(keepRow);
    rememberHistory(conversation.id,(historyCache.get(conversation.id)||[]).filter(keepRow));
    setRows(windowRows.current);
  };
  const selection=useMessageSelection({rows,snapshot,active,report,forget});
  const selecting=useRef(false);
  selecting.current=selection.enabled;
  const history=useCallback(async(earlier=false)=>{
    if(!native||loadingRef.current||(!earlier&&selecting.current))return;
    const previous=windowRows.current;
    if(earlier&&!previous.length)return;
    const token=revision.current;
    const valid=()=>revision.current===token&&currentQuery.current===search&&(earlier||!selecting.current);
    const read=(before:number|null)=>call<MessageView[]>('history',{conversation:conversation.id,before,limit:100,query:search.trim()});
    loadingRef.current=true;
    try{
      const list=await read(earlier?previous[0].rowId:null);
      if(!valid())return;
      if(earlier){
        expanded.current=true;
        windowRows.current=[...list,...previous];
        setHasMore(list.length===100);
      }else{
        if(!search.trim())rememberHistory(conversation.id,list);
        if(!expanded.current||!previous.length||list.length<100){
          windowRows.current=list;
          setHasMore(list.length===100);
        }else{
          // IDs need not be contiguous. Bridge bursts until a page overlaps.
          const pages=[list];
          let first=list[0].rowId;
          const end=previous[previous.length-1].rowId;
          while(first>end){
            const page=await read(first);
            if(!valid())return;
            if(!page.length){setHasMore(false);first=0;break}
            if(page[0].rowId>=first)throw new Error('历史记录游标没有前进');
            first=page[0].rowId;
            pages.push(page);
            if(page.length<100){setHasMore(false);first=0;break}
          }
          windowRows.current=[...previous.filter(r=>r.rowId<first),...pages.reverse().flat()];
        }
      }
      setRows(windowRows.current);
    }catch(e){if(valid())report(String(e))}
    finally{if(token===revision.current)loadingRef.current=false}
  },[conversation.id,search,report]);
  useEffect(()=>{
    expanded.current=false;setHasMore(true);
    windowRows.current=search.trim()?[]:historyCache.get(conversation.id)||[];
    setRows(windowRows.current);
    attachedRef.current=false;stickToBottom.current=true;
    void history();
    const t=setInterval(()=>void history(),1000);
    return()=>{clearInterval(t);revision.current++;loadingRef.current=false};
  },[conversation.id,search,history]);
  const loadOlder=()=>history(true);
  const virtual=useVirtualizer({count:rows.length,getScrollElement:()=>scroll.current,estimateSize:()=>75,overscan:7,getItemKey:i=>rows[i]?.message.id??i});
  const timelineHeight=virtual.getTotalSize();
  useLayoutEffect(()=>{
    const id=rows.at(-1)?.message.id;
    if(!id||!scroll.current)return;
    if(!attachedRef.current||stickToBottom.current){
      // Virtual rows change height after measurement. Keep the bottom anchored
      // only if it was pinned before the insert, never while reading history.
      scroll.current.scrollTop=scroll.current.scrollHeight;
      attachedRef.current=true;
    }
  },[timelineHeight,rows.at(-1)?.message.id]);
  useEffect(()=>{draftCache.set(conversation.id,draft);if(!draft)draftCache.delete(conversation.id);const input=textarea.current;if(input){input.style.height='auto';input.style.height=Math.min(134,input.scrollHeight)+'px'}},[draft,conversation.id]);
  useEffect(()=>{if(showSearch)searchInput.current?.focus()},[showSearch]);
  useEffect(()=>{const handler=(e:globalThis.KeyboardEvent)=>{if(selecting.current||document.querySelector('[role=dialog]'))return;if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='f'){e.preventDefault();setShowSearch(true)}else if(e.key==='Escape'&&showSearch){setShowSearch(false);setSearch('')}};window.addEventListener('keydown',handler);return()=>window.removeEventListener('keydown',handler)},[showSearch]);
  const onScroll=()=>{const el=scroll.current;if(!el)return;const near=el.scrollHeight-el.scrollTop-el.clientHeight<100;stickToBottom.current=near;setAtBottom(near)};
  useEffect(()=>{const el=scroll.current;if(!el)return;let frame=0;let height=el.clientHeight;const observer=new ResizeObserver(()=>{const changed=height!==el.clientHeight;height=el.clientHeight;if(changed&&stickToBottom.current&&rows.length){cancelAnimationFrame(frame);frame=requestAnimationFrame(()=>{if(stickToBottom.current)el.scrollTop=el.scrollHeight})}});observer.observe(el);return()=>{observer.disconnect();cancelAnimationFrame(frame)}},[rows.length,virtual]);
  const jumpBottom=()=>{stickToBottom.current=true;virtual.scrollToIndex(rows.length-1,{align:'end'});setAtBottom(true)};

  const send=async(e?:FormEvent)=>{e?.preventDefault();if(!draft.trim()||loading||!native)return;watchMotionBudget();flightCancel.current?.();const text=draft;const r=textarea.current?.getBoundingClientRect();const origin=r?{x:r.x+3,y:r.y-2}:null;setLoading(true);try{const messageId=await call<string>('send_text',{conversation:conversation.id,text});setFreshMessage(messageId);setSendPulse(v=>v+1);setDraft(current=>current===text?'':current);attachedRef.current=false;await history();if(origin&&!reduced&&getAppearance().style==='ink'&&activeRef.current&&scroll.current){flightCancel.current?.();flightCancel.current=travelMessage(origin,messageId,scroll.current);}await refresh()}catch(e){report(String(e))}finally{setLoading(false)}};
  const stageFiles=useCallback((items:PendingAttachment[])=>{
      if(!activeRef.current||!items.length)return;
      if(sendBusy.current||batch?.running){report('正在提交附件，请稍后再添加。');return}
      const current=pendingRef.current,known=new Set(current.flatMap(x=>x.path?[x.path]:[]));
      const added:PendingAttachment[]=[];
      for(const item of items){if(item.path){if(known.has(item.path))continue;known.add(item.path)}added.push(item)}
      const next=[...current,...added];
      if(next.length>32){report('最多同时预览32项附件，请先发送或移除部分附件。');return}
      if(next.reduce((n,x)=>n+(x.bytes?.length||0),0)>16*1024*1024){report('粘贴的图片/字节总量限16 MB，请先发送或移除部分附件。');return}
      pendingRef.current=next;setPendingFiles(next);
  },[report,batch?.running]);
  const stagePaths=useCallback((paths:string[])=>{
    if(!paths.length||!activeRef.current)return;
    if(paths.length>32){report('一次最多预览32项附件，请分批发送。');return}
    const items=paths.map((path,i)=>({id:++attachmentSequence,name:path.startsWith('content://')?'Android 文档 '+(i+1):basename(path),path}));
    stageFiles(items);
    const docs=items.filter(item=>android&&item.path.startsWith('content://'));
    if(!docs.length)return;
    void call<string[]>('document_names',{uris:docs.map(item=>item.path)}).then(names=>{
      if(!activeRef.current||!Array.isArray(names))return;
      const labels=new Map(docs.map((item,i)=>[item.id,names[i]?.trim()]));
      setPendingFiles(old=>old.map(item=>({...item,name:labels.get(item.id)||item.name})));
    }).catch(()=>{ /* Some providers cannot supply names until open. Keep the numbered labels. */ });
  },[stageFiles,report]);
  const sendPending=async()=>{
      if(!pendingFiles.length||sendBusy.current||loading||!activeRef.current)return;
      sendBusy.current=true;setLoading(true);
      const id=conversation.id;
      try{
        const {firstError,count}=await submitBatch(id,pendingFiles,keep);
        if(!firstError)setPendingFiles([]);
        if(firstError)report(title+' 已加入 '+count+' 项，发送附件失败：'+firstError);
        else if(!activeRef.current)report(title+' 已加入 '+count+' 项');
        if(activeRef.current){attachedRef.current=false;await history()}
        await refresh();
      }catch(e){report(String(e))}
      finally{sendBusy.current=false;setLoading(false)}
  };
  useEffect(()=>{
    if(!active||selection.enabled)return;
    preview.current=items=>{
      if(!activeRef.current)return;
      const links=items.flatMap(item=>'url' in item?[item.url]:[]);
      if(links.length)setDraft(text=>[text,...links].filter(Boolean).join('\n'));
      const paths=items.flatMap(item=>'path' in item?[item.path]:[]);
      if(paths.length)stagePaths(paths);
      const images=items.flatMap(item=>'bytes' in item?[{id:++attachmentSequence,...item,size:item.bytes.length,preview:imagePreview(item.name,item.bytes)}]:[]);
      if(images.length)stageFiles(images);
    };
    return ()=>{preview.current=null};
  },[active,selection.enabled,preview,stagePaths,stageFiles]);
  const selectFile=async(folder=false)=>{setAttachments(false);try{const files=await open({directory:folder,multiple:!folder});if(files)stagePaths(Array.isArray(files)?files:[files])}catch(e){report(String(e))}};
  const title=targetLabel(conversation,snapshot);
  const insertText=useCallback((text:string,el:HTMLTextAreaElement)=>{
      if(!activeRef.current||!el.isConnected)return;
      const start=el.selectionStart??el.value.length,end=el.selectionEnd??start;
      setDraft(el.value.slice(0,start)+text+el.value.slice(end));
      requestAnimationFrame(()=>{if(el.isConnected&&document.activeElement===el)el.setSelectionRange(start+text.length,start+text.length)});
  },[]);
  const nativePaste=useCallback(async(el:HTMLTextAreaElement,fallbackText='')=>{
      if(pasteBusy.current||sendBusy.current||!native||!activeRef.current)return;pasteBusy.current=true;
      try{
        const result=await call<WindowsClipboard>('read_windows_clipboard');
        if(!activeRef.current||!el.isConnected)return;
        if(result?.kind==='files')stagePaths(result.paths);
        else if(result?.kind==='image'){
          if(result.bytes.length>16*1024**2)throw new Error('粘贴图片限 16 MB；较大的图片请作为文件发送');
          stageFiles([{id:++attachmentSequence,name:result.name,bytes:result.bytes,size:result.bytes.length,preview:imagePreview(result.name,result.bytes)}]);
        }else if(result?.kind==='text')insertText(result.text,el);else if(fallbackText)insertText(fallbackText,el);
      }catch(e){report('读取 Windows 剪贴板失败：'+String(e))}
      finally{pasteBusy.current=false}
  },[stagePaths,stageFiles,insertText,report]);
  useEffect(()=>{
      if(!windowsDesktop||!active||selection.enabled)return;
      const handler=(e:globalThis.KeyboardEvent)=>{
          if(e.defaultPrevented||e.repeat||e.isComposing||!(e.ctrlKey||e.metaKey)||e.key.toLowerCase()!=='v'||document.querySelector('[role="dialog"]'))return;
          const target=e.target;if(target instanceof Element&&target.closest('input,textarea,select,[contenteditable=true],button,a'))return;
          const input=textarea.current;if(!input||!activeRef.current)return;
          e.preventDefault();input.focus();void nativePaste(input);
      };
      window.addEventListener('keydown',handler);return()=>window.removeEventListener('keydown',handler)
  },[active,nativePaste,selection.enabled]);
  const paste=async(e:ClipboardEvent<HTMLTextAreaElement>)=>{
      if(!native)return;
      if(windowsDesktop){e.preventDefault();void nativePaste(e.currentTarget,e.clipboardData.getData('text/plain'));return}
      if(!e.clipboardData.files.length)return;e.preventDefault();
      try{const items:PendingAttachment[]=[];let total=0;for(const file of Array.from(e.clipboardData.files).slice(0,32)){total+=file.size;if(total>16*1024**2)throw new Error('粘贴文件限 16 MB；大文件请直接拖入或使用附件按钮');const bytes=Array.from(new Uint8Array(await file.arrayBuffer()));const name=file.name||'clipboard.png';items.push({id:++attachmentSequence,name,bytes,size:file.size,preview:imagePreview(name,bytes)})}stageFiles(items)}
      catch(e){report(String(e))}
  };
  return <>
    <div className="chat-header"><IconButton title="返回会话" className="mobile-back" onClick={selection.enabled?selection.exit:onBack}><ChevronLeft size={25}/></IconButton><button className="chat-person" onClick={()=>setDetails(true)} aria-label="会话信息"><Avatar id={conversation.id} name={title} group={conversation.group} size={42}/><div className="chat-heading"><h2>{title}</h2><span>{conversation.group?<><Users size={12}/>{group?.members.length||0} 台设备 · 群聊</>:<><span className={'presence-inline '+(nearby.some(d=>d.id===conversation.id)?'seen':'')}/>{nearby.some(d=>d.id===conversation.id)?'附近发现':'未发现广播'}</>}</span></div></button><div className="actions">
      <IconButton title="多选消息" disabled={loading||!rows.length||selection.enabled} onClick={()=>selection.begin()}><ListChecks size={22}/></IconButton>
      <IconButton disabled={selection.enabled} title="搜索聊天记录" onClick={()=>{setShowSearch(v=>!v);setSearch('')}}><Search size={21}/></IconButton><IconButton title="更多会话信息" onClick={()=>setDetails(true)}><MoreHorizontal size={24}/></IconButton></div></div>
    <AnimatePresence initial={false}>{showSearch&&<motion.div className="chat-search" initial={{height:0}} animate={{height:'auto'}} exit={{height:0}} transition={reduced?{duration:0}:flow}><div className="chat-search-inner"><label className="search-box"><Search size={17}/><input ref={searchInput} disabled={selection.enabled} value={search} onChange={e=>setSearch(e.target.value)} placeholder="搜索消息或文件名" aria-label="搜索聊天记录"/></label><IconButton title="关闭搜索" disabled={selection.enabled} onClick={()=>{setSearch('');setShowSearch(false)}}><X size={19}/></IconButton></div></motion.div>}</AnimatePresence>
    <div className="chat-notice"><LockKeyhole size={12}/> 设备间加密通信 · 记录分别保存在参与设备</div>
    <div className="message-area">
    <div className="message-scroll" ref={scroll} onScroll={onScroll}>
     {hasMore&&rows.length>=100&&<button className="load-more" onClick={()=>void loadOlder()}>加载较早消息 <ChevronDown size={14}/></button>}
     {!rows.length?<Empty icon={<MessageCircle size={32} strokeWidth={1.5}/>} heading={search?'没有搜索结果':'开始聊天'} description={search?'换个关键词试试。':'发送消息或文件。对方暂时不可达时，消息会在本机等待送达。'}/>:<div className="virtual-messages" style={{height:timelineHeight}}>{virtual.getVirtualItems().map(v=>{const row=rows[v.index],prev=rows[v.index-1];const newDay=!prev||new Date(row.message.sentAt).toDateString()!==new Date(prev.message.sentAt).toDateString();const grouped=!!prev&&!newDay&&prev.outgoing===row.outgoing&&prev.message.sender===row.message.sender&&row.message.sentAt-prev.message.sentAt<120000;return <div key={v.key} data-index={v.index} ref={virtual.measureElement} className="virtual-row" style={{transform:`translateY(${v.start}px)`}}>{newDay&&<div className="day-divider"><span>{dayLabel(row.message.sentAt)}</span></div>}<MessageBubble selection={selection} row={row} fresh={row.message.id===freshMessage} snapshot={snapshot} grouped={grouped} groupChat={conversation.group} onRemove={()=>{setDeleteOwned(false);setRemove(row)}} report={report}/></div>})}</div>}
    </div>
    <AnimatePresence>{!atBottom&&rows.length>0&&!search&&<motion.button type="button" className="jump-bottom" title="跳到最新消息" aria-label="跳到最新消息" onClick={jumpBottom} initial={{y:4,opacity:.85}} animate={{y:0,opacity:1}} exit={{y:4,opacity:0}} transition={reduced?{duration:0}:flow}><ArrowDown size={21}/></motion.button>}</AnimatePresence>
    {dragging&&<div className="drop-overlay"><div><FolderOpen size={34}/><strong>松开以预览</strong><span>确认后发送到 {title}</span></div></div>}
    </div>
    {selection.bar}
    <form hidden={selection.enabled} inert={selection.enabled} className="composer" onSubmit={send}>
      {batch?.running?<div className="pending-head" role="status">正在向 {title} 提交附件 · 剩余 {batch.remaining.length} 项，切换页面后继续</div>:pendingFiles.length>0&&<section className="pending-attachments" aria-label="待发送附件"><div className="pending-head"><div><strong>待发送附件 · {pendingFiles.length}</strong><small>发送到 {title} · 文件不会自动发送</small></div><button type="button" className="text-button" disabled={loading} onClick={()=>setPendingFiles([])}>全部移除</button></div><div className="pending-list">{pendingFiles.map(item=><div className="pending-item" key={item.id}>{item.preview?<img className="pending-preview" src={item.preview} alt="图片预览"/>:<span className="file-icon"><File size={21}/></span>}<div><strong title={item.name}>{item.name}</strong><small>{item.size!==undefined?formatBytes(item.size):'本地文件 / 文件夹'}</small></div><button type="button" title="移除附件" aria-label={'移除附件 '+item.name} className="icon-button" disabled={loading} onClick={()=>setPendingFiles(v=>v.filter(x=>x.id!==item.id))}><X size={17}/></button></div>)}</div><div className="pending-actions">{!android&&<label className="check-label"><input type="checkbox" checked={keep} onChange={e=>setKeep(e.target.checked)} disabled={loading}/>保留文件副本</label>}<button type="button" className="primary compact" disabled={loading||sendBusy.current} onClick={()=>void sendPending()}><Send size={17}/>确认发送附件</button></div></section>}
      <AnimatePresence initial={false}>{attachments&&<motion.div className="attachment-tray" initial={{height:0}} animate={{height:'auto'}} exit={{height:0}} transition={reduced?{duration:0}:flow}><svg className="tray-ink" viewBox="0 0 300 12" preserveAspectRatio="none" aria-hidden="true"><motion.path d="M2 9 C47 4 76 7 123 5 S216 8 298 4" fill="none" stroke="var(--accent)" strokeWidth="1.5" strokeLinecap="round" vectorEffect="non-scaling-stroke" initial={{opacity:1}} animate={{opacity:1}} exit={{opacity:1}} transition={{duration:reduced?0:.34,ease:flowEase}}/></svg><div className="attachment-inner"><button type="button" disabled={loading||!native} onClick={()=>void selectFile()}><span><File size={23}/></span>文件 / 图片</button><button type="button" disabled={loading||!native||android} onClick={()=>void selectFile(true)}><span><Folder size={23}/></span>{android?'文件夹（电脑）':'文件夹'}</button><button type="button" onClick={()=>{setAttachments(false);onMulti()}}><span><Users size={23}/></span>多设备</button>{android?<span className="compose-keep"><ShieldCheck size={15}/> Android 文件将保留本机副本</span>:<label className="compose-keep"><input type="checkbox" checked={keep} onChange={e=>setKeep(e.target.checked)}/>保留文件副本</label>}</div></motion.div>}</AnimatePresence>
      <div className="composer-main"><IconButton title={attachments?'关闭附件菜单':'添加附件'} className={'attach-toggle '+(attachments?'opened':'')} onClick={()=>{watchMotionBudget();setAttachments(v=>!v)}}><motion.span animate={{rotate:attachments?45:0}} transition={reduced?{duration:0}:flow}><Plus size={23}/></motion.span></IconButton><textarea ref={textarea} value={draft} onChange={e=>setDraft(e.target.value)} onPaste={paste} rows={1} placeholder="发送消息" aria-label="输入消息" onKeyDown={e=>{if(windowsDesktop&&(e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='v'&&!e.nativeEvent.isComposing&&!e.repeat){e.preventDefault();void nativePaste(e.currentTarget);return}if(e.key==='Enter'&&!e.shiftKey&&!e.nativeEvent.isComposing&&(!matchMedia('(pointer:coarse)').matches||e.ctrlKey||e.metaKey)){e.preventDefault();void send()}}}/><motion.button type="submit" title="发送消息" aria-label="发送消息" className="send" disabled={!draft.trim()||loading||!native}>{loading?<Clock size={20}/>:<motion.span key={sendPulse} initial={sendPulse&&!reduced?{x:-2,y:4}:false} animate={{x:0,y:0}} transition={{duration:reduced?0:.18,ease:flowEase}}><Send size={27} strokeWidth={1.7}/></motion.span>}</motion.button></div>
      <div className="compose-bottom"><span>Enter 发送 · Shift + Enter 换行</span><div><IconButton title="发送文件" disabled={loading||!native} onClick={()=>void selectFile()}><Paperclip size={18}/></IconButton>{!android&&<IconButton title="发送文件夹" disabled={loading||!native} onClick={()=>void selectFile(true)}><Folder size={18}/></IconButton>}<IconButton title="发送至多个设备" onClick={onMulti}><Users size={18}/></IconButton></div></div>
    </form>
    {remove&&<Modal title="删除本地消息" description="仅删除本机聊天记录，不会撤回对方设备已经收到的内容。未完成的发送需要先取消。" onClose={()=>setRemove(null)}>{remove.owned&&remove.localFile&&<label className="check-label"><input type="checkbox" checked={deleteOwned} onChange={e=>setDeleteOwned(e.target.checked)}/>同时删除 LanPeer 保存的附件副本</label>}<div className="dialog-footer"><button className="secondary" onClick={()=>setRemove(null)}>取消</button><button className="danger" onClick={async()=>{try{await call('delete_message',{id:remove.message.id,deleteOwnedFile:deleteOwned});forget(new Set([remove.message.id]));setRemove(null);await history();await refresh()}catch(e){report(String(e))}}}>删除</button></div></Modal>}
    {avatarEdit&&<AvatarEditor targetId={conversation.id} name={title} group={conversation.group} onClose={()=>setAvatarEdit(false)}/>}
    {details&&<Modal title={title} description={conversation.group?'固定成员名单由群发起者签名，各设备独立保存聊天记录。':'设备只有在双方核对身份后才允许通信。'} onClose={()=>setDetails(false)}>{group?<div className="pick-list">{group.members.map(id=><div className="pick-row" key={id}><Avatar id={id} name={id===snapshot.id?snapshot.settings.name:snapshot.peers.find(p=>p.id===id)?.name||id.slice(0,8)} size={32}/><span>{id===snapshot.id?'本机':peerLabel(id,snapshot)} {id===group.owner?'（发起者）':''}</span></div>)}</div>:<code className="fingerprint">{conversation.id}</code>}<div className="dialog-footer"><button className="secondary" onClick={()=>{setDetails(false);setAvatarEdit(true)}}>自定义本地头像</button><button className="secondary" onClick={()=>setDetails(false)}>关闭</button></div></Modal>}
  </>
}
function MessageBubble({row,fresh,snapshot,grouped,groupChat,onRemove,report,selection}:{selection:MessageSelection;row:MessageView;fresh:boolean;snapshot:Snapshot;grouped:boolean;groupChat:boolean;onRemove:()=>void;report:(s:string)=>void}){
  const m=row.message;const file=!!m.filename;const image=file&&/\.(png|jpe?g|webp|gif|bmp)$/i.test(m.filename);const video=file&&/\.(mp4|webm|mov)$/i.test(m.filename);
  const name=row.outgoing?snapshot.settings.name:peerLabel(m.sender,snapshot);
  const queue=file?snapshot.outbox.filter(o=>o.messageId===m.id):[];const single=queue.length===1?queue[0]:undefined;const realPct=single&&single.total?Math.max(0,Math.min(100,Math.round(single.sent/single.total*100))):0;const refresh=useData(s=>s.refresh);const control=async(action:string)=>{if(!single)return;try{await call('transfer_control',{id:m.id,peer:single.peerId,action});await refresh()}catch(e){report(String(e))}};const [confirmOpen,setConfirmOpen]=useState(false);const [menu,setMenu]=useState(false);const risky=/\.(exe|msi|bat|cmd|ps1|vbs|js|jse|wsf|wsh|lnk|scr|com|reg|hta|url|apk|sh|desktop)$/i.test(m.filename);const openFile=()=>{if(risky){setConfirmOpen(true);return}void call('open_attachment',{id:m.id,allowRisky:false}).catch(e=>report(String(e)))};
  const dragStart=useRef<{x:number;y:number;pointerId:number}|null>(null);const draggedAt=useRef(0);
  const fileLocal=Boolean(row.localFile);
  const desktopExport=windowsDesktop&&fileLocal&&!selection.enabled;
  const dragFile=(e:React.PointerEvent<HTMLElement>)=>{if(!desktopExport||e.button!==0||e.ctrlKey||e.metaKey||e.target instanceof Element&&e.target.closest('button,video,a'))return;dragStart.current={x:e.clientX,y:e.clientY,pointerId:e.pointerId};};
  const dragMove=(e:React.PointerEvent<HTMLElement>)=>{const start=dragStart.current;if(!start||start.pointerId!==e.pointerId)return;if(!(e.buttons&1)){dragStart.current=null;return}if(Math.hypot(e.clientX-start.x,e.clientY-start.y)<6)return;dragStart.current=null;draggedAt.current=performance.now();e.preventDefault();void call<string>('drag_attachment',{id:m.id}).catch(e=>report('系统拖放失败：'+String(e)))};
  const copyFile=()=>{setMenu(false);void call('copy_attachment_file',{id:m.id}).then(()=>report('已复制文件，可粘贴到资源管理器或其他应用。')).catch(e=>report(String(e)))};
  const revealFile=()=>{setMenu(false);void call('reveal_attachment',{id:m.id}).catch(e=>report(String(e)))};
  const saveFile=async()=>{try{const path=await save({defaultPath:m.filename});if(path)await call('save_attachment',{id:m.id,path})}catch(e){report(String(e))}};
  return <div {...selection.rowProps(row)} className={'message-row '+(row.outgoing?'out':'in')+(grouped?' grouped':'')}>
    {selection.marker(row)}{!row.outgoing&&<span className={'message-avatar '+(grouped?'invisible':'')}><Avatar id={m.sender} name={name} size={36}/></span>}<div className="message-body" inert={selection.enabled}>{groupChat&&!row.outgoing&&!grouped&&<div className="message-meta"><span>{name}</span></div>}<div data-message-id={m.id} className={'bubble '+(file?'file-bubble':'')+(fresh?' fresh-bubble':'')}><InkOutline kind={file?'file':row.outgoing?'out':'bubble'} seedKey={m.id}/>
    {file?<>{row.owned&&row.localFile&&image&&<img className={`media-preview${desktopExport?' native-file-drag':''}`} draggable={false} loading="lazy" src={convertFileSrc(row.localFile)} alt={m.filename} onPointerDown={dragFile} onPointerMove={dragMove} onPointerUp={()=>dragStart.current=null} onPointerCancel={()=>dragStart.current=null} onPointerLeave={()=>dragStart.current=null} onDragStart={e=>e.preventDefault()} onClick={()=>{if(performance.now()-draggedAt.current>500||draggedAt.current===0)openFile()}}/>}
    {row.owned&&row.localFile&&video&&<video className="media-preview" preload="metadata" controls src={convertFileSrc(row.localFile)}/>}
    <div className={`file-card${desktopExport?' native-file-drag':''}`} title={desktopExport?'按住文件卡片拖到资源管理器或其他支持的应用':undefined} onPointerDown={dragFile} onPointerMove={dragMove} onPointerUp={()=>dragStart.current=null} onPointerCancel={()=>dragStart.current=null} onPointerLeave={()=>dragStart.current=null} onDragStart={e=>e.preventDefault()}><span className="file-icon">{m.folderArchive?<Folder size={24}/>:image?<ImageIcon size={22}/>:<FileText size={23}/>}</span><div><strong title={m.filename}>{m.filename}</strong><small>{formatBytes(m.fileSize)} · {m.folderArchive?'文件夹归档':'原文件'}</small></div><IconButton title="打开本地文件" disabled={!fileLocal} onClick={openFile}><ExternalLink size={16}/></IconButton><IconButton title="另存为" disabled={!fileLocal} onClick={()=>void saveFile()}><Download size={17}/></IconButton></div>{single&&<div className="inline-transfer"><div className="transfer-indicator"><ProgressRing value={realPct} paused={single.status==='paused'}/><span>{single.status==='sending'?'正在发送':single.status==='paused'?'已暂停':single.status==='queued'?'等待连接':single.status==='rejected'?'对方拒绝':single.status==='cancelled'?'已取消':'未送达'}</span>{['queued','sending'].includes(single.status)?<IconButton title="暂停发送" onClick={()=>void control('pause')}><Pause size={18}/></IconButton>:single.status==='rejected'?<Resend task={single} recipient={peerLabel(single.peerId,snapshot)} report={report}/>:['paused','cancelled'].includes(single.status)?<IconButton title="重新尝试发送" onClick={()=>void control('resume')}><Play size={18}/></IconButton>:null}</div><ProgressLine value={realPct} paused={single.status==='paused'}/><small>{formatBytes(single.sent)} / {formatBytes(single.total)} · 写入连接</small></div>}{queue.length>1&&<div className="inline-transfer">多设备传输 · {queue.length} 项未送达，请在传输页管理</div>}</>:<p>{m.text}</p>}
    </div><div className="bubble-footer"><span>{time(m.sentAt)}</span>{row.outgoing&&(row.delivered===row.recipients&&row.delivered>0?<CheckCheck size={14}/>:row.rejected||row.cancelled?<AlertCircle size={13}/>:row.reissued?<RefreshCw size={13}/>:<Clock size={13}/>)}<span className="delivery-status">{messageStatus(row)}</span><IconButton title="消息操作" onClick={()=>setMenu(true)}><MoreHorizontal size={17}/></IconButton></div></div>{menu&&<Modal title="消息操作" description={file?m.filename:'仅操作本机聊天记录。'} onClose={()=>setMenu(false)}><div className="action-list"><button onClick={()=>{setMenu(false);selection.begin(row)}}><span className="action-icon"><ListChecks size={20}/></span><span>多选</span></button>{desktopExport&&<><button onClick={copyFile}><span className="action-icon"><Copy size={20}/></span><span>复制文件到剪贴板</span></button><button onClick={revealFile}><span className="action-icon"><FolderOpen size={20}/></span><span>打开文件位置</span></button></>}{!file&&<button onClick={()=>{void navigator.clipboard.writeText(m.text).then(()=>report('已复制')).catch(()=>report('无法访问剪贴板'));setMenu(false)}}><span className="action-icon"><Copy size={20}/></span><span>复制文本</span></button>}<button className="destructive-action" onClick={()=>{setMenu(false);onRemove()}}><span className="action-icon"><Trash2 size={20}/></span><span>删除本地消息</span></button></div></Modal>}{confirmOpen&&<Modal title="打开潜在可执行文件" description="这个文件可能执行代码或启动安装器。仅在你信任来源且确认文件安全时继续；接收并不代表安全。" onClose={()=>setConfirmOpen(false)}><div className="dialog-footer"><button className="secondary" onClick={()=>setConfirmOpen(false)}>取消</button><button className="danger" onClick={()=>{setConfirmOpen(false);void call('open_attachment',{id:m.id,allowRisky:true}).catch(e=>report(String(e)))}}>仍然打开</button></div></Modal>}</div>
}
function Devices({snapshot,onPair,onChat,onSettings,report}:{snapshot:Snapshot;onPair:(device?:Discovery)=>void;onChat:(id:string)=>void;onSettings:()=>void;report:(s:string)=>void}){
  const nearby=useData(s=>s.nearby);const warning=useData(s=>s.discoveryError);const refreshDevices=useData(s=>s.refreshDevices);const refresh=useData(s=>s.refresh);
  const [edit,setEdit]=useState<{id:string;ip:string;port:string}|null>(null);const [deviceMenu,setDeviceMenu]=useState<string|null>(null);
  const pending=nearby.filter(d=>!snapshot.peers.some(p=>p.id===d.id&&p.trusted));const [revoke,setRevoke]=useState<string|null>(null);
  const labels=[{id:snapshot.id,name:snapshot.settings.name},...nearby.filter(d=>d.id!==snapshot.id),...snapshot.peers.filter(p=>!nearby.some(d=>d.id===p.id))];
  return <><div className="page-heading"><div><h1>设备</h1><p>连接和管理可信设备。</p></div><button className="primary" onClick={()=>onPair()}><Plus size={18}/>连接设备</button></div>
    <div className="info-panel"><div className="info-icon"><ShieldCheck size={24}/></div><div><h3>{displayDeviceName(snapshot.id,snapshot.settings.name,labels)}</h3><p>本机 · 局域网设备</p></div><button className="secondary" onClick={onSettings}>更改名称</button></div>
    {[true,false].map(trusted=>{
      const shown=snapshot.peers.filter(p=>p.trusted===trusted);
      if(!trusted&&!shown.length)return null;
      return <section key={String(trusted)}>
      <div className="section-row"><h2>{trusted?'可信设备':'已撤销信任'} <span className="count">{shown.length}</span></h2></div>
      <div className="device-grid">{shown.map(p=><article className="device-card" key={p.id}><Avatar id={p.id} name={p.name}/><button type="button" className="device-info" onClick={()=>p.trusted?onChat(p.id):onPair(nearby.find(d=>d.id===p.id))}><strong>{displayDeviceName(p.id,p.name,labels)}</strong><small>{nearby.some(d=>d.id===p.id)?"附近发现":"未发现广播"}</small><span className={p.trusted?'verified':'muted'}>{p.trusted?<ShieldCheck size={13}/>:<AlertCircle size={13}/>}{p.trusted?"已核对身份":"已撤销信任"}</span></button><div className="device-actions"><IconButton title="打开对话" disabled={!p.trusted} onClick={()=>onChat(p.id)}><MessageCircle size={20}/></IconButton><IconButton title="设备操作" onClick={()=>setDeviceMenu(p.id)}><MoreHorizontal size={22}/></IconButton></div></article>)}</div>
      </section>
    })}
    {!snapshot.peers.some(p=>p.trusted)&&<div className="quiet-empty">尚未连接设备。选择附近设备并核对六位数字后，即可发送文件与消息。</div>}
    <div className="section-row"><h2>附近设备 <span className="count">{pending.length}</span></h2><button className="text-button" onClick={()=>void refreshDevices()}><RefreshCw size={15}/>刷新</button></div>
    {warning&&<div className="inline-error">附近发现暂时不可用，可以刷新或使用高级连接。</div>}
    {pending.map(d=><div className="nearby-row" key={d.id}><Avatar id={d.id} name={d.name} size={36}/><div><strong>{displayDeviceName(d.id,d.name,labels)}</strong><small>附近可连接 · 尚未验证</small></div><button className="primary" onClick={()=>onPair(d)} aria-label={`连接 ${displayDeviceName(d.id,d.name,labels)}`}>连接</button></div>)}
    {!pending.length&&<div className="quiet-empty"><WifiOff size={18}/>暂时没有新的设备。请确认双方处于同一局域网并开启 LanPeer；若 Windows 防火墙询问，请仅允许专用网络访问。</div>}
    {deviceMenu&&<Modal title={peerLabel(deviceMenu,snapshot)} description="管理设备连接和信任状态。" onClose={()=>setDeviceMenu(null)}><div className="action-list"><button disabled={!snapshot.peers.find(p=>p.id===deviceMenu)?.trusted} onClick={()=>{const found=nearby.find(d=>d.id===deviceMenu);setEdit({id:deviceMenu,ip:found?.address||'',port:String(found?.port||45455)});setDeviceMenu(null)}}><span className="action-icon"><Link2 size={20}/></span><span>更新设备地址</span><ChevronRight size={18}/></button><button disabled={!snapshot.peers.find(p=>p.id===deviceMenu)?.trusted} onClick={()=>{setRevoke(deviceMenu);setDeviceMenu(null)}} className="destructive-action"><span className="action-icon"><ShieldCheck size={20}/></span><span>撤销信任</span><ChevronRight size={18}/></button></div></Modal>}
    {revoke&&<Modal title={"撤销设备信任 · "+peerLabel(revoke,snapshot)} description="以后该设备将无法与本机建立认证连接。历史保留，待发队列取消；重新连接需要再次核对六位数字或完整设备指纹。" onClose={()=>setRevoke(null)}><div className="dialog-footer"><button className="secondary" onClick={()=>setRevoke(null)}>取消</button><button className="danger" onClick={async()=>{try{await call('revoke_peer',{id:revoke});await refresh();setRevoke(null)}catch(e){report(String(e))}}}>撤销信任</button></div></Modal>}
    {edit&&<Modal title={"更新设备地址 · "+peerLabel(edit.id,snapshot)} description="保存新地址不会改变已信任的证书指纹。支持私有地址及 CGNAT 虚拟局域网。" onClose={()=>setEdit(null)}><label className="field">IP<input value={edit.ip} onChange={e=>setEdit({...edit,ip:e.target.value})}/></label><label className="field">端口<input type="number" min="1" max="65535" value={edit.port} onChange={e=>setEdit({...edit,port:e.target.value})}/></label><div className="dialog-footer"><button className="secondary" onClick={()=>setEdit(null)}>取消</button><button className="primary" onClick={async()=>{try{await call('update_peer_ip',{id:edit.id,ip:edit.ip,port:Number(edit.port)});await refresh();setEdit(null)}catch(e){report(String(e))}}}>保存</button></div></Modal>}
  </>
}
function ProgressLine({value,paused=false}:{value:number;paused?:boolean}){
 const reduced=useReducedMotion(), ink=useRef<SVGPathElement>(null), nib=useRef<SVGCircleElement>(null);
 const clip=useRef<SVGRectElement>(null),clipId='progress-'+useId().replace(/[^a-z0-9_-]/gi,'');
 const p=Math.max(0,Math.min(100,Number.isFinite(value)?value:0));
 const live=useRef(p/100), raf=useRef(0);
 const d=useAppearance().style==='rounded'?"M3 7 H197":"M3 10 C36 10 53 5 76 7 S111 9 134 7 S167 8 197 3";
 useLayoutEffect(()=>{
   const line=ink.current,point=nib.current;if(!line||!point)return;
   const from=live.current,to=p/100;const start=performance.now(),len=line.getTotalLength();
   const draw=(n:number)=>{
     const pos=line.getPointAtLength(len*n);
     // A non-scaling stroke uses viewport distances. Clip in SVG coordinates instead.
     clip.current?.setAttribute('width',String(n>=1?200:pos.x));
     line.style.opacity=n>0?'':'0';
     point.setAttribute('cx',String(pos.x));
     point.setAttribute('cy',String(pos.y));
     point.style.opacity=n>0&&n<1?'':'0';
     live.current=n;
   };
   if(reduced||paused||Math.abs(from-to)<.0001){draw(to);return}
   draw(from);const tick=(t:number)=>{const f=Math.max(0,Math.min(1,(t-start)/170));const smooth=1-Math.pow(1-f,2);draw(from+(to-from)*smooth);if(f<1)raf.current=requestAnimationFrame(tick)};
   raf.current=requestAnimationFrame(tick);return()=>cancelAnimationFrame(raf.current);
 },[p,reduced,paused,d]);
 return <svg className={'sketch-progress traced-progress'+(paused?' paused':'')} role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(p)} viewBox="0 0 200 14" preserveAspectRatio="none"><path d={d} className="progress-track-line" fill="none" vectorEffect="non-scaling-stroke"/><defs><clipPath id={clipId}><rect ref={clip} x="0" y="0" width="0" height="14"/></clipPath></defs><path ref={ink} d={d} clipPath={'url(#'+clipId+')'} className="progress-ink" fill="none" vectorEffect="non-scaling-stroke"/><circle ref={nib} r="2.25" fill="var(--accent)" stroke="var(--paper)" strokeWidth=".6" vectorEffect="non-scaling-stroke"/></svg>
}
function ProgressRing({value,paused=false}:{value:number;paused?:boolean}){const reduced=useReducedMotion();const p=Math.max(0,Math.min(100,Number.isFinite(value)?value:0));return <span className="sketch-ring"><svg viewBox="0 0 56 56" aria-hidden="true"><circle cx="28" cy="28" r="24" fill="none" className="progress-track-line"/><motion.circle cx="28" cy="28" r="24" transform="rotate(-90 28 28)" fill="none" className="progress-ink" initial={false} animate={{pathLength:p/100}} transition={{duration:reduced||paused?0:.19,ease:'easeOut'}}/></svg><strong>{Math.round(p)}%</strong></span>}
function useRates(snapshot:Snapshot){
 const previous=useRef(new Map<string,{bytes:number;at:number;rate:number}>());
 const [rates,setRates]=useState<Record<string,number>>({});
 useEffect(()=>{
   const now=performance.now();const result:Record<string,number>={};const next=new Map<string,{bytes:number;at:number;rate:number}>();
   const sample=(key:string,bytes:number,active:boolean)=>{const old=previous.current.get(key);let rate=0;if(active&&old&&bytes>old.bytes&&now>old.at){const fresh=(bytes-old.bytes)*1000/(now-old.at);rate=old.rate?old.rate*.4+fresh*.6:fresh;}if(rate>0)result[key]=rate;next.set(key,{bytes,at:now,rate})};
   for(const o of snapshot.offers)sample("in:"+o.id,o.received,o.status==="approved");
   for(const o of snapshot.outbox)sample("out:"+o.messageId+o.peerId,o.sent,o.status==="sending");
   previous.current=next;setRates(result);
 },[snapshot]);
 return rates;
}
function rateLabel(rate:number|undefined,total:number,done:number){
 if(!rate||total<=done)return '';
 const seconds=Math.ceil((total-done)/rate);
 return ` · ${formatBytes(rate)}/s · 约 ${seconds>=60?Math.ceil(seconds/60)+' 分钟':seconds+' 秒'}`;
}
function Transfers({snapshot,report}:{snapshot:Snapshot;report:(s:string)=>void}){
 const rates=useRates(snapshot);const refresh=useData(s=>s.refresh);const control=async(id:string,peer:string,action:string)=>{try{await call('transfer_control',{id,peer,action});await refresh()}catch(e){report(String(e))}};
 const decide=async(id:string,approve:boolean)=>{try{await call('decide_offer',{id,approve});await refresh()}catch(e){report(String(e))}};
 const name=(id:string)=>peerLabel(id,snapshot);
 return <><div className="page-heading"><div><h1>传输</h1><p>查看待接收文件与发送进度。</p></div><button className="secondary" onClick={()=>void refresh()}><RefreshCw size={16}/>刷新</button></div>
 <div className="section-row"><h2>接收队列 <span className="count">{snapshot.offers.length}</span></h2></div>
 {snapshot.offers.map(o=><article className="transfer-card" key={o.id}><div className="transfer-top"><span className="file-icon"><Download size={20}/></span><div><strong>{o.name}</strong><small>来自 {name(o.sender)} · {formatBytes(o.size)}</small></div><span className="pill">{o.status==='pending'?'等待批准':'等待/正在接收'}</span></div><ProgressLine value={o.size?o.received/o.size*100:0}/><div className="transfer-bottom"><span>{formatBytes(o.received)} / {formatBytes(o.size)}{rateLabel(rates['in:'+o.id],o.size,o.received)}</span>{o.status==='approved'&&<Abandon offer={o} sender={name(o.sender)} decide={decide}/>}{o.status==='pending'&&<div><button className="secondary" onClick={()=>void decide(o.id,false)}>拒绝</button><button className="primary compact" onClick={()=>void decide(o.id,true)}>接收</button></div>}</div></article>)}
 {!snapshot.offers.length&&<div className="quiet-empty">没有待接收附件。</div>}
 <div className="section-row"><h2>发送队列 <span className="count">{snapshot.outbox.length}</span></h2></div>
 {snapshot.outbox.map(o=><article className="transfer-card" key={o.messageId+o.peerId}><div className="transfer-top"><span className="file-icon"><Send size={20}/></span><div><strong>{o.name||'消息'} → {name(o.peerId)}</strong><small>{formatBytes(o.sent)}{o.total?(' / '+formatBytes(o.total)):''} 已写入连接{rateLabel(rates['out:'+o.messageId+o.peerId],o.total,o.sent)}</small></div><span className="pill">{({queued:'排队中',sending:'发送中',paused:'已暂停',rejected:'对方拒绝',cancelled:'已取消'} as Record<string,string>)[o.status]||o.status}</span></div>{o.total>0&&<ProgressLine value={o.sent/o.total*100} paused={o.status==='paused'}/>}{o.error&&<p className="muted">{o.error}</p>}<div className="transfer-bottom"><span>未确认前不视为送达</span><div>{['queued','sending'].includes(o.status)&&<IconButton title="暂停" onClick={()=>void control(o.messageId,o.peerId,'pause')}><Pause size={18}/></IconButton>}</div><div>{o.status==='rejected'&&o.name?<Resend task={o} recipient={name(o.peerId)} report={report}/>:['paused','queued','cancelled'].includes(o.status)&&<IconButton title="重新尝试" onClick={()=>void control(o.messageId,o.peerId,'resume')}><Play size={18}/></IconButton>}</div>{['queued','paused','sending'].includes(o.status)&&<IconButton title="取消" onClick={()=>void control(o.messageId,o.peerId,'cancel')}><X size={18}/></IconButton>}</div></article>)}
 {!snapshot.outbox.length&&<div className="quiet-empty"><CheckCheck size={18}/>没有待发送任务。</div>}
 </>
}
function SettingsPage({snapshot,report}:{snapshot:Snapshot;report:(s:string)=>void}){
 const motionPref=useMotionPreference();const limited=useReducedMotion();
 const [avatarOpen,setAvatarOpen]=useState(false);const [name,setName]=useState(snapshot.settings.name);const [auto,setAuto]=useState(snapshot.settings.autoReceive);const [max,setMax]=useState(String(snapshot.settings.maxReceiveBytes/1024**3));const [saving,setSaving]=useState<'name'|'transfer'|null>(null);const refresh=useData(s=>s.refresh);
 const editedName=useRef(false),editedTransfer=useRef(false),saveBusy=useRef(false);
 useEffect(()=>{if(!editedName.current)setName(snapshot.settings.name);if(!editedTransfer.current){setAuto(snapshot.settings.autoReceive);setMax(String(snapshot.settings.maxReceiveBytes/1024**3))}},[snapshot.settings.name,snapshot.settings.autoReceive,snapshot.settings.maxReceiveBytes]);
 const validName=name.trim().length>0&&new TextEncoder().encode(name.trim()).length<=128;
 const maxNumber=Number(max),validMax=max.trim()!==''&&Number.isFinite(maxNumber)&&maxNumber>=0&&maxNumber<=128;
 const apply=async(section:'name'|'transfer')=>{
   if(!native||saveBusy.current||!snapshot.id||section==='name'&&!validName||section==='transfer'&&!validMax)return;
   saveBusy.current=true;setSaving(section);
   try{
     // Refresh authoritative settings so one category cannot overwrite a pending edit in the other.
     const latest=await call<Snapshot>('snapshot'),settings:Settings={...latest.settings,...(section==='name'?{name:name.trim()}:{autoReceive:auto,maxReceiveBytes:Math.round(maxNumber*1024**3)})};
     await call('save_settings',{settings});
     if(section==='name')editedName.current=false;else editedTransfer.current=false;
     await refresh();report(section==='name'?'设备名称已保存。':'传输设置已保存。');
   }catch(e){report(String(e))}finally{saveBusy.current=false;setSaving(null)}
 };
 const backup=async()=>{try{const parent=await open({directory:true,multiple:false});if(typeof parent!=='string')return;const path=await join(parent,`LanPeer-backup-${new Date().toISOString().replace(/[:.]/g,'-')}`);await call('export_backup',{path});report('历史数据库及受管附件已导出；不包含身份私钥。')}catch(e){report(String(e))}};
 return <><div className="page-heading"><div><h1>设置</h1><p>管理本机、外观、传输及本地数据。</p></div></div>
 <section className="settings-card"><div className="settings-section-heading"><h2>我的设备</h2><span>本机身份</span></div><div className="profile-avatar-setting"><Avatar id={snapshot.id} name={snapshot.settings.name} size={60}/><div><strong>本机头像</strong><p>原色图片 · 仅本机显示</p></div><button className="secondary" disabled={!snapshot.id} onClick={()=>setAvatarOpen(true)}>更换头像</button></div>{avatarOpen&&<AvatarEditor targetId={snapshot.id} name={snapshot.settings.name} own onClose={()=>setAvatarOpen(false)}/>}<label className="field">显示名称<input value={name} onChange={e=>{editedName.current=true;setName(e.target.value)}} maxLength={64}/></label><p className="settings-help">设备指纹由本机证书生成；更改名称不会改变身份。</p><div className="settings-inline-actions"><button className="primary" disabled={!native||!snapshot.id||!validName||saving!==null} onClick={()=>void apply('name')}>{saving==='name'?'正在保存…':'保存设备名称'}</button></div></section>
 <AppearanceSettings motion={motionPref} limited={limited} setMotion={setMotionPreference} onReset={()=>report('已恢复外观默认值；头像、传输设置和聊天记录未更改。')}/>
 {native&&!android&&<section className="settings-card"><div className="settings-section-heading"><h2>快捷发送</h2><span>仅本机生效</span></div><QuickDropSetting/></section>}
 <section className="settings-card"><div className="settings-section-heading"><h2>接收与存储</h2><span>实际传输策略</span></div><label className="toggle-row"><div><strong>自动接收可信设备的文件</strong><p>关闭后，未超限的附件将在传输中心等待批准；不会影响文本消息接收。</p></div><input type="checkbox" role="switch" checked={auto} onChange={e=>{editedTransfer.current=true;setAuto(e.target.checked)}}/></label><label className="field">单个接收文件最大大小（GiB）<input type="number" inputMode="decimal" min="0" max="128" step="0.5" value={max} onChange={e=>{editedTransfer.current=true;setMax(e.target.value)}}/></label><p className="settings-help">1 GiB = 1024 MiB，范围 0–128；超过上限的附件不会接收。设为 0 时只允许空文件。</p><div className="settings-inline-actions"><button className="primary" disabled={!native||!snapshot.id||!validMax||saving!==null} onClick={()=>void apply('transfer')}>{saving==='transfer'?'正在保存…':'保存传输设置'}</button></div></section>
 <section className="settings-card"><div className="settings-section-heading"><h2>连接</h2><span>只读状态</span></div><dl className="settings-facts"><dt>连接方式</dt><dd>局域网直连</dd><dt>本机服务端口</dt><dd>{snapshot.id?snapshot.port:'未连接'}</dd><dt>已信任设备</dt><dd>{snapshot.peers.filter(p=>p.trusted).length} 台</dd><dt>中心服务器</dt><dd>无需服务器</dd></dl><p className="settings-help">请在设备页面连接另一台设备。Android 后台、系统通知与开机启动尚未完整验证，因此此处不提供无效开关。</p></section>
 <section className="settings-card"><div className="settings-section-heading"><h2>本地数据</h2><span>离线保留</span></div><div className="setting-action"><FolderDown size={23}/><div><strong>导出本地历史备份</strong><p>导出数据库和已保存的附件副本；不会导出私钥或外部路径引用的文件。恢复工具仍待验证。</p></div><button className="secondary" disabled={!native||android} onClick={()=>void backup()}>导出</button></div>{android&&<p className="settings-help">Android 文档目录备份适配尚未完成；可使用桌面导出功能。</p>}</section>
 <div className="about"><ShieldCheck size={20}/><span>LanPeer 0.3.5 · 开发预览<br/>仅局域网 P2P，无中心服务。</span></div></>
}
