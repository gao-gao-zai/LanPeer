import {useCallback,useEffect,useRef,useState,useSyncExternalStore,type ChangeEvent,type PointerEvent} from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import {Check,ImagePlus,RotateCcw,X} from 'lucide-react';
import './avatar.css';

const PREFIX='lanpeer.avatar.v1:';
const CHANGE_EVENT='lanpeer:avatar-change';
const MAX_SOURCE_BYTES=12*1024*1024;
const MAX_OUTPUT_CHARS=400*1024;
const MAX_STORE_CHARS=3*1024*1024;
const MAX_PIXELS=24_000_000;
const OUTPUT_SIZE=256;
const keyFor=(id:string)=>PREFIX+encodeURIComponent(id);
// Persisted images are bounded; cache validated values so each message-list poll
// does not repeatedly parse base64 or call synchronous WebView storage.
const avatarCache=new Map<string,string|null>();
const clamp=(n:number,min:number,max:number)=>Math.max(min,Math.min(max,n));

function getAvatar(id?:string):string|null {
  if(!id)return null;
  const key=keyFor(id);
  if(avatarCache.has(key))return avatarCache.get(key)??null;
  let saved:string|null=null;
  try{
    const value=localStorage.getItem(key);
    if(value&&value.length<=MAX_OUTPUT_CHARS&&/^data:image\/png;base64,[A-Za-z0-9+/]+={0,2}$/.test(value))saved=value;
  }catch{/* Storage may be blocked in a browser preview. */}
  // Cache misses are inexpensive but limit entries for arbitrary stale peer IDs.
  if(avatarCache.size>=256)avatarCache.clear();
  avatarCache.set(key,saved);
  return saved;
}
function subscribe(listener:()=>void){
  const storageListener=(event:StorageEvent)=>{if(event.key===null){avatarCache.clear();listener()}else if(event.key.startsWith(PREFIX)){avatarCache.delete(event.key);listener()}};
  window.addEventListener('storage',storageListener);
  window.addEventListener(CHANGE_EVENT,listener);
  return()=>{window.removeEventListener('storage',storageListener);window.removeEventListener(CHANGE_EVENT,listener)};
}
function useAvatar(id?:string){
  const get=useCallback(()=>getAvatar(id),[id]);
  return useSyncExternalStore(subscribe,get,()=>null);
}
function saveAvatar(id:string,value:string|null){
  if(!id||id.length>256)throw new Error('设备身份尚未准备好，请稍后重试。');
  const key=keyFor(id);
  if(value===null)localStorage.removeItem(key);
  else{
    if(value.length>MAX_OUTPUT_CHARS)throw new Error('裁切后的图片仍然过大，请尝试其他图片。');
    let total=value.length;
    for(let i=0;i<localStorage.length;i++){
      const other=localStorage.key(i);
      if(other?.startsWith(PREFIX)&&other!==key)total+=localStorage.getItem(other)?.length||0;
    }
    if(total>MAX_STORE_CHARS)throw new Error('本机头像存储空间已满，可先恢复不需要的自定义头像。');
    localStorage.setItem(key,value);
  }
  avatarCache.set(key,value);
  window.dispatchEvent(new Event(CHANGE_EVENT));
}
function hash(value:string){let n=2166136261;for(const c of value)n=Math.imul(n^c.charCodeAt(0),16777619)>>>0;return n}

function DefaultAvatar({name,id,group}:{name:string;id?:string;group:boolean}){
  const variant=hash(id||name)%4;
  return <svg className="lp-avatar-art" viewBox="0 0 64 64" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    {group?<g>
      <path d="M13 33c-3-2-5-5-5-9 0-5 4-9 9-9s9 4 9 9c0 4-2 7-5 9"/>
      <path d="M3 47c1-8 7-13 14-13 4 0 7 1 9 4"/>
      <path d="M43 33c-3-2-5-5-5-9 0-5 4-9 9-9s9 4 9 9c0 4-2 7-5 9M38 38c2-3 5-4 9-4 7 0 13 5 14 13"/>
      <path d="M25 35c-3-2-5-5-5-10a12 12 0 0 1 24 0c0 5-2 8-5 10"/>
      <path d="M15 55c1-12 7-18 17-18s16 6 17 18" fill="var(--lp-avatar-paper)"/>
      <path d="M24 39l8 8 8-8" stroke="var(--lp-avatar-accent)" strokeWidth="2.3"/>
      <path d="M7 47h5m40 0h5" stroke="var(--lp-avatar-accent)"/>
    </g>:<g>
      <path d="M11 61c1-9 6-14 15-17l3-6m24 23c-1-9-6-14-15-17l-3-6"/>
      <path d="M24 45c2 5 5 7 8 7 4 0 7-2 9-7M18 58c7 2 15 3 28-1" stroke="var(--lp-avatar-accent)" strokeWidth="2.2"/>
      {variant===0?<><path d="M17 23c-3-12 5-19 16-19 15 0 20 10 15 23l-4-2-2-13c-6 5-14 8-24 9z" fill="currentColor" strokeWidth="1.1"/><path d="M22 12c4-4 11-5 16-4" stroke="var(--lp-avatar-paper)"/></>:variant===1?<><path d="M17 26c-3-17 6-23 16-23 13 0 19 8 18 23l-5 12-3-18C36 20 28 15 24 13l-5 18z" fill="currentColor" strokeWidth="1.1"/><path d="M20 15c3-7 13-10 20-5" stroke="var(--lp-avatar-paper)"/></>:variant===2?<><path d="M17 23c-2-10 4-20 17-20 10 0 17 6 17 15l-6 7-3-13c-9 6-18 6-25 11z" fill="currentColor"/><path d="M12 14c3-7 9-11 18-12m11 5 8 7" stroke="var(--lp-avatar-accent)"/></>:<><path d="M17 25c-5-14 6-23 16-22 13 0 22 10 17 23l-6-9-2-8c-6 8-13 8-24 11z" fill="currentColor"/><path d="M22 12c3-5 11-8 16-5" stroke="var(--lp-avatar-paper)"/></>}
      <path d="M20 23v7c0 7 5 15 12 15s12-8 12-15v-7" fill="var(--lp-avatar-paper)"/>
      <path d="M20 27c-5-4-6 4 0 7m24-7c5-4 6 4 0 7"/>
      {variant===2?<><path d="M21 27h10v7H21zM34 27h10v7H34zM31 29h3" strokeWidth="1.2"/><path d="M26 30h.1m13 0h.1" strokeWidth="2.6"/></>:<path d="M26 29h.1m12 0h.1" strokeWidth="2.4"/>}
      <path d="M32 31l-1 4h3m-5 4c2 1 4 1 6-1" strokeWidth="1.25"/>
      {variant===1&&<path d="M16 26c-4 13 5 19 1 28 6-3 8-8 7-14m22-15c6 12-3 19 1 27-7-4-7-9-6-12" strokeWidth="1.8"/>}
    </g>}
  </svg>;
}

/** Avatar images are local display preferences, keyed by stable device/group ID, not names. */
export function Avatar({name,id,group=false,size=44}:{name:string;id?:string;group?:boolean;size?:number}){
  const data=useAvatar(id);
  const [failed,setFailed]=useState<string|null>(null);
  const custom=!!data&&failed!==data;
  return <span className={'avatar lp-avatar '+(custom?'lp-avatar-custom':'lp-avatar-default')} style={{width:size,height:size}} role="img" aria-label={name+' 的头像'}>
    {custom?<img src={data!} alt="" draggable={false} onError={()=>setFailed(data)}/>:<DefaultAvatar name={name} id={id} group={group}/>}
  </span>;
}

type Crop={zoom:number;x:number;y:number};
const INITIAL_CROP:Crop={zoom:1,x:0,y:0};
function cropArea(image:{naturalWidth:number;naturalHeight:number},crop:Crop){
  const w=image.naturalWidth,h=image.naturalHeight,side=Math.min(w,h)/clamp(crop.zoom,1,3);
  return {side,x:(w-side)*(clamp(crop.x,-1,1)+1)/2,y:(h-side)*(clamp(crop.y,-1,1)+1)/2};
}
function drawCrop(canvas:HTMLCanvasElement,image:HTMLImageElement,crop:Crop,size=OUTPUT_SIZE){
  canvas.width=size;canvas.height=size;
  const ctx=canvas.getContext('2d');
  if(!ctx)throw new Error('当前设备无法初始化图片裁切。');
  const area=cropArea(image,crop);
  ctx.clearRect(0,0,size,size);
  ctx.imageSmoothingQuality='high';
  ctx.drawImage(image,area.x,area.y,area.side,area.side,0,0,size,size);
}
async function supportedMime(file:File):Promise<string>{
  const b=new Uint8Array(await file.slice(0,32).arrayBuffer());
  const ascii=(offset:number,length:number)=>String.fromCharCode(...b.slice(offset,offset+length));
  if(b[0]===0x89&&ascii(1,3)==='PNG'&&b[4]===13&&b[5]===10&&b[6]===26&&b[7]===10)return 'image/png';
  if(b[0]===0xff&&b[1]===0xd8&&b[2]===0xff)return 'image/jpeg';
  if(ascii(0,6)==='GIF87a'||ascii(0,6)==='GIF89a')return 'image/gif';
  if(ascii(0,4)==='RIFF'&&ascii(8,4)==='WEBP')return 'image/webp';
  if(ascii(0,2)==='BM')return 'image/bmp';
  if(ascii(4,4)==='ftyp'&&['avif','avis'].includes(ascii(8,4)))return 'image/avif';
  throw new Error('请选择 PNG、JPG、WebP、GIF、BMP 或 AVIF 图片。不支持 SVG 等可执行格式。');
}
async function decodeImage(file:File){
  if(!file.size||file.size>MAX_SOURCE_BYTES)throw new Error('请选择不超过 12 MB 的图片。');
  const mime=await supportedMime(file);
  // The Tauri CSP permits data: images, not blob: URLs. Decode only a sniffed raster.
  const uri=await new Promise<string>((resolve,reject)=>{
    const reader=new FileReader();
    reader.onerror=()=>reject(new Error('无法读取此图片。'));
    reader.onload=()=>typeof reader.result==='string'?resolve(reader.result):reject(new Error('无法读取此图片。'));
    reader.readAsDataURL(new Blob([file],{type:mime}));
  });
  const image=await new Promise<HTMLImageElement>((resolve,reject)=>{
    const img=new Image();img.decoding='async';
    img.onload=()=>resolve(img);img.onerror=()=>reject(new Error('当前设备不支持此图片或文件已损坏。'));
    img.src=uri;
  });
  const {naturalWidth:w,naturalHeight:h}=image;
  if(!w||!h||w>8192||h>8192||w*h>MAX_PIXELS)throw new Error('图片分辨率过高，请先缩小（最长边 8192 px、总像素 2400 万以内）。');
  return image;
}

export function AvatarEditor({targetId,name,group=false,own=false,onClose,onSaved}:{targetId:string;name:string;group?:boolean;own?:boolean;onClose:()=>void;onSaved?:()=>void}){
  const current=useAvatar(targetId),[image,setImage]=useState<HTMLImageElement|null>(null),[crop,setCrop]=useState<Crop>(INITIAL_CROP);
  const [error,setError]=useState(''),[loading,setLoading]=useState(false),[reset,setReset]=useState(false);
  const input=useRef<HTMLInputElement>(null),canvas=useRef<HTMLCanvasElement>(null),seq=useRef(0);
  const drag=useRef<{id:number;x:number;y:number;crop:Crop;display:number}|null>(null);
  useEffect(()=>()=>{seq.current++},[]);
  useEffect(()=>{if(image&&canvas.current){try{drawCrop(canvas.current,image,crop)}catch(e){setError(String(e instanceof Error?e.message:e))}}},[image,crop]);
  async function choose(event:ChangeEvent<HTMLInputElement>){
    const file=event.currentTarget.files?.[0];event.currentTarget.value='';
    if(!file)return;
    const request=++seq.current;setLoading(true);setError('');
    try{
      const decoded=await decodeImage(file);
      if(request!==seq.current)return;
      setImage(decoded);setCrop(INITIAL_CROP);setReset(false);
    }catch(e){if(request===seq.current)setError(e instanceof Error?e.message:String(e))}
    finally{if(request===seq.current)setLoading(false)}
  }
  function startDrag(event:PointerEvent<HTMLCanvasElement>){
    if(!image||event.button!==0)return;
    drag.current={id:event.pointerId,x:event.clientX,y:event.clientY,crop:{...crop},display:event.currentTarget.getBoundingClientRect().width};
    event.currentTarget.setPointerCapture(event.pointerId);
  }
  function moveDrag(event:PointerEvent<HTMLCanvasElement>){
    const initial=drag.current;
    if(!initial||!image||initial.id!==event.pointerId)return;
    const {side}=cropArea(image,initial.crop),roomX=image.naturalWidth-side,roomY=image.naturalHeight-side;
    const dx=(event.clientX-initial.x)*side/Math.max(initial.display,1),dy=(event.clientY-initial.y)*side/Math.max(initial.display,1);
    setCrop({...initial.crop,x:roomX>0?clamp(initial.crop.x-2*dx/roomX,-1,1):0,y:roomY>0?clamp(initial.crop.y-2*dy/roomY,-1,1):0});
  }
  function endDrag(){drag.current=null}
  function save(){
    if(loading||(!image&&!reset))return;
    try{
      let output:string|null=null;
      if(!reset&&image){
        const c=document.createElement('canvas');drawCrop(c,image,crop);
        output=c.toDataURL('image/png');
        if(output.length>MAX_OUTPUT_CHARS){drawCrop(c,image,crop,192);output=c.toDataURL('image/png')}
        if(!output.startsWith('data:image/png;base64,'))throw new Error('无法生成头像，请重试。');
      }
      saveAvatar(targetId,output);onSaved?.();onClose();
    }catch(e){
      setError(e instanceof DOMException?'本机头像保存失败：存储空间不足或不可用。':e instanceof Error?e.message:String(e));
    }
  }
  const area=image?cropArea(image,crop):null;
  return <Dialog.Root open onOpenChange={v=>{if(!v)onClose()}}>
    <Dialog.Portal><Dialog.Overlay className="lp-avatar-overlay"/>
      <Dialog.Content className="lp-avatar-editor" onOpenAutoFocus={e=>{if(matchMedia('(max-width:699px)').matches)e.preventDefault()}}>
        <header className="lp-avatar-editor-head"><div><Dialog.Title>{own?'设置我的头像':'设置本机显示头像'}</Dialog.Title><Dialog.Description>{name} · {own?'仅本机显示，不改变设备身份，也不会同步给其他设备。':'仅修改本机对该会话的头像显示，不会通知对方。'}</Dialog.Description></div><Dialog.Close asChild><button className="lp-avatar-close" type="button" aria-label="关闭头像编辑"><X size={20}/></button></Dialog.Close></header>
        <div className="lp-avatar-editor-main">
          <section className="lp-avatar-crop-section" aria-label="头像裁切预览">
            {image?<><div className="lp-avatar-crop-frame"><canvas ref={canvas} role="img" aria-label="圆形头像裁切预览，可拖动图片" onPointerDown={startDrag} onPointerMove={moveDrag} onPointerUp={endDrag} onPointerCancel={endDrag} onLostPointerCapture={endDrag}/></div><p>拖动图片调整位置，滑动下方控件精细裁切。</p></>:<div className="lp-avatar-before">{reset?<span className="avatar lp-avatar lp-avatar-default" style={{width:120,height:120}} role="img" aria-label="默认头像"><DefaultAvatar name={name} id={targetId} group={group}/></span>:<Avatar name={name} id={targetId} group={group} size={120}/>}<p>{reset?'将恢复默认线描头像':'当前头像'}</p></div>}
            <input ref={input} className="lp-avatar-file" type="file" aria-label="选择头像图片文件" accept="image/png,image/jpeg,image/webp,image/gif,image/bmp,image/avif" onChange={choose}/>
            <button className="lp-avatar-pick" type="button" disabled={loading} onClick={()=>input.current?.click()}><ImagePlus size={17}/>{loading?'正在读取…':image?'更换图片':'选择图片'}</button>
          </section>
          {image&&area&&<section className="lp-avatar-controls" aria-label="精细裁切">
            <label><span>缩放</span><input aria-label="头像缩放" type="range" min={1} max={3} step={.01} value={crop.zoom} onChange={e=>setCrop(c=>({...c,zoom:Number(e.target.value)}))}/><output>{crop.zoom.toFixed(2)}×</output></label>
            <label><span>左右位置</span><input aria-label="头像左右位置" type="range" min={-1} max={1} step={.01} disabled={image.naturalWidth-area.side<.5} value={crop.x} onChange={e=>setCrop(c=>({...c,x:Number(e.target.value)}))}/><output>{Math.round(crop.x*100)}%</output></label>
            <label><span>上下位置</span><input aria-label="头像上下位置" type="range" min={-1} max={1} step={.01} disabled={image.naturalHeight-area.side<.5} value={crop.y} onChange={e=>setCrop(c=>({...c,y:Number(e.target.value)}))}/><output>{Math.round(crop.y*100)}%</output></label>
            <button className="lp-avatar-text" type="button" onClick={()=>setCrop(INITIAL_CROP)}><RotateCcw size={15}/> 重置裁切</button>
          </section>}
          <p className="lp-avatar-format">支持照片、动漫、透明 PNG 等图片。保留原色及透明度，保存为静态头像；图片不超过 12 MB。</p>
          {error&&<p className="lp-avatar-error" role="alert">{error}</p>}
        </div>
        <footer className="lp-avatar-editor-footer">
          <button className="lp-avatar-text" type="button" disabled={loading||(!current&&!image)} onClick={()=>{setImage(null);setReset(true);setError('')}}><RotateCcw size={15}/> 恢复默认</button>
          <div><Dialog.Close asChild><button className="lp-avatar-cancel" type="button">取消</button></Dialog.Close><button className="lp-avatar-save" type="button" disabled={loading||!targetId||(!image&&!reset)} onClick={save}><Check size={17}/> 保存头像</button></div>
        </footer>
      </Dialog.Content>
    </Dialog.Portal>
  </Dialog.Root>;
}
