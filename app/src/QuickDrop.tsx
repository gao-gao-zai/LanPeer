import {useEffect,useRef,useState} from 'react';
import {listen} from '@tauri-apps/api/event';
import {getCurrentWebview} from '@tauri-apps/api/webview';
import {Send} from 'lucide-react';
import {Modal} from './Widgets';
import {android,call,native,useData} from './state';
import {availableTarget,targetLabel} from './chatTargets';
import type {Conversation,Snapshot} from './types';

type Incoming={
  type:'enter'|'over'|'drop'|'leave';
  position?:{x:number;y:number};
  paths?:string[];
  image?:{name:string;bytes:number[]};
  url?:string;
  error?:string;
};
export type DropItem={path:string}|{url:string}|{name:string;bytes:number[]};
export type Preview={current:((items:DropItem[])=>void)|null};
type Batch={target:Conversation;label:string;items:DropItem[]};
const limit=16*1024*1024;
const preference='lanpeer-confirm-sidebar-drop';
function shouldConfirm() {
  try{return localStorage.getItem(preference)==='yes'}catch{return false}
}
export function QuickDropSetting() {
  const [confirm,setConfirm]=useState(shouldConfirm);
  const [failed,setFailed]=useState(false);
  return <label className="toggle-row">
    <div><strong>拖到会话时先确认</strong>
      <p>拖到左侧会话默认直接发送。拖入正在聊天的窗口仍会先预览。{failed&&'本机无法保存此设置。'}</p>
    </div>
    <input type="checkbox" role="switch" checked={confirm} onChange={e=>{
      try{
        localStorage.setItem(preference,e.target.checked?'yes':'no');
        setConfirm(e.target.checked);
        setFailed(false);
      }catch{setFailed(true)}
    }}/>
  </label>;
}

function webLink(raw:string):string {
  const value=raw.trim();
  if(value.length<=8192 && !/[\u0000-\u001f\u007f]/.test(value) && /^https?:\/\/[^\s\\]+$/i.test(value)){
    try{if(new URL(value).hostname)return value}catch{/* invalid URL */}
  }
  throw Error('请拖入一个完整的 HTTP 或 HTTPS 链接');
}

function readDrop(event:Incoming,transfer?:DataTransfer):Promise<DropItem[]> {
  if(event.error)throw Error(event.error);
  if(event.paths?.length){
    if(event.paths.length>32)throw Error('一次最多拖入 32 项，请分批发送。');
    return Promise.resolve(event.paths.map(path=>({path})));
  }
  if(event.image){
    if(event.image.bytes.length>limit)throw Error('图片超过 16 MiB，请作为文件拖入。');
    return Promise.resolve([event.image]);
  }
  // Browser DataTransfer is only readable synchronously within the drop event.
  if(transfer?.files.length){
    const files=Array.from(transfer.files);
    if(files.length>32||files.reduce((n,f)=>n+f.size,0)>limit||
       Array.from(transfer.items).some(i=>i.webkitGetAsEntry?.()?.isDirectory))
      throw Error('大文件或目录请从资源管理器拖入，或使用附件按钮。');
    return Promise.all(files.map(async file=>({
      name:file.name,bytes:Array.from(new Uint8Array(await file.arrayBuffer()))
    })));
  }
  const links=transfer?.getData('text/uri-list').split(/\r?\n/)
    .map(x=>x.trim()).filter(x=>x&&!x.startsWith('#'));
  if(links&&links.length>1)throw Error('一次请拖入一个网页链接。');
  const url=webLink(event.url||links?.[0]||transfer?.getData('text/plain')||'');
  return Promise.resolve([{url}]);
}
function itemName(item:DropItem) {
  return 'url' in item?item.url:'path' in item?item.path.split(/[\\/]/).filter(Boolean).at(-1):item.name;
}

// The target is captured at release. Changing the active conversation or page
// cannot redirect an in-flight batch. Failures are reported for each batch.
async function enqueue({target,label,items}:Batch,report:(msg:string)=>void) {
  const conversation=target.id;
  let sent=0,firstFailure='';
  report('正在准备发送至 '+label+' · '+items.length+' 项');
  for(const item of items) {
    try{
      if(!availableTarget(target,useData.getState().snapshot))throw Error('请先核对设备信任状态');
      if('path' in item)await call('send_file',{conversation,path:item.path,keepCopy:true});
      else if('url' in item)await call('send_text',{conversation,text:item.url});
      else await call('send_pasted',{conversation,name:item.name,bytes:item.bytes});
      sent++;
    }catch(e){
      firstFailure ||= (itemName(item)||'附件').slice(0,50)+' · '+String(e);
    }
  }
  report(label+' · 已加入发送队列 '+sent+'/'+items.length+(firstFailure?'。失败：'+firstFailure:''));
  await useData.getState().refresh();
}

export function useQuickDrop(active:boolean,chats:Conversation[],snapshot:Snapshot,report:(text:string)=>void) {
  const [hover,setHover]=useState('');
  const [pending,setPending]=useState<Batch|null>(null);
  const preview=useRef<Preview['current']>(null);
  const latest=useRef({chats,snapshot});
  latest.current={chats,snapshot};
  const chain=useRef(Promise.resolve());
  function submit(batch:Batch) {
    chain.current=chain.current.then(()=>enqueue(batch,report)).catch(e=>report(String(e)));
  }

  useEffect(()=>{
    if(!active||!native||android||pending)return;
    let alive=true;
    const unlisten:(()=>void)[]=[];
    const hold=(registration:Promise<()=>void>)=>void registration.then(release=>{
      if(alive)unlisten.push(release);else release();
    }).catch(e=>{if(alive)report('无法接收拖放：'+String(e))});
    let marked='';
    function mark(id='') {
      if(marked===id)return;
      marked=id;
      setHover(id);
    }
    function clear(){mark()}
    function route(event:Incoming,transfer?:DataTransfer) {
      if(!alive)return;
      const p=event.position;
      if(!p||event.type==='leave'||document.querySelector('[role="dialog"]'))return clear();
      const scale=transfer?1:window.devicePixelRatio;
      const element=document.elementFromPoint(p.x/scale,p.y/scale);
      if(!element||element.closest('[inert]'))return clear();
      const button=element.closest<HTMLElement>('.conversation-item[data-chat-id]');
      const {chats,snapshot}=latest.current;
      const target=button&&chats.find(c=>c.id===button.dataset.chatId);
      const editor=element.closest('.chat-stage')&&preview.current;
      const valid=target&&availableTarget(target,snapshot);
      const id=valid?target.id:editor?'@preview':'';
      if(event.type!=='drop')return mark(id);
      const previous=marked;
      clear();
      if(target&&!valid)return report('这台设备或群成员尚未完成互认，请先检查设备列表。');
      if(!id)return;
      if(previous&&previous!==id)return report('拖放位置已变化，请重新拖到目标会话。');
      try {
        const reading=readDrop(event,transfer);
        void reading.then(items=>{
          if(target) {
            const batch={target,items,label:targetLabel(target,snapshot)};
            if(shouldConfirm())setPending(batch);
            else submit(batch);
          }else if(editor&&editor===preview.current)editor(items);
        }).catch(e=>report(String(e)));
      }catch(e){report(String(e))}
    }

    hold(getCurrentWebview().onDragDropEvent(e=>route(e.payload)));
    hold(listen<Incoming>('lanpeer://native-drop',e=>route(e.payload)));
    const drag=(e:DragEvent)=>{
      const transfer=e.dataTransfer;
      if(!transfer)return;
      const inList=e.target instanceof Element&&e.target.closest('.conversation-item');
      if(!inList){
        clear();
        // Preserve native editing of the composer. Never navigate away on drop.
        if(!(e.target instanceof Element&&e.target.closest('textarea,input')))e.preventDefault();
        return;
      }
      e.preventDefault();
      transfer.dropEffect='copy';
      route({type:e.type==='drop'?'drop':'over',position:{x:e.clientX,y:e.clientY}},transfer);
    };
    const leave=(e:DragEvent)=>{if(!e.relatedTarget)clear()};
    window.addEventListener('dragover',drag);
    window.addEventListener('dragenter',drag);
    window.addEventListener('drop',drag);
    window.addEventListener('dragleave',leave);
    window.addEventListener('dragend',clear);
    window.addEventListener('blur',clear);
    return ()=>{
      alive=false;
      clear();
      unlisten.forEach(release=>release());
      window.removeEventListener('dragover',drag);
      window.removeEventListener('dragenter',drag);
      window.removeEventListener('drop',drag);
      window.removeEventListener('dragleave',leave);
      window.removeEventListener('dragend',clear);
      window.removeEventListener('blur',clear);
    };
  },[active,!!pending,report]);

  const confirmation=pending&&<Modal title="确认快捷发送" description={'发送到 '+pending.label+' · '+pending.items.length+' 项'} onClose={()=>setPending(null)}>
    <ul className="quick-drop-list">{pending.items.map((item,i)=><li key={i}>{itemName(item)}</li>)}</ul>
    <div className="dialog-footer">
      <button className="secondary" onClick={()=>setPending(null)}>取消</button>
      <button className="primary" onClick={()=>{setPending(null);submit(pending)}}><Send size={17}/>确认发送</button>
    </div>
  </Modal>;
  return {hover,preview,confirmation,confirm:!!hover&&shouldConfirm()};
}
