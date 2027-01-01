import {useCallback,useEffect,useLayoutEffect,useRef,useState} from 'react';
import {listen} from '@tauri-apps/api/event';
import {getCurrentWebview} from '@tauri-apps/api/webview';
import {FileText,Folder,Image as Picture,Link2,MonitorSmartphone,Send,Users} from 'lucide-react';
import {Modal} from './Widgets';
import {android,call,native,useData} from './state';
import {availableTarget,peerLabel,targetLabel} from './chatTargets';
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
type Candidate=DropItem|{file:File};
type Kind='file'|'folder'|'image'|'link';
type Destination={
  target:Conversation;label:string;localId:string;
  recipients:{id:string;label:string}[];
};
type Batch=Destination & {
  items:Candidate[];kinds?:Kind[];checking?:boolean;error?:string;
};
const limit=16*1024*1024;
const changed='设备信任或群成员已变化，请取消后重新核对。';
const icons={file:FileText,folder:Folder,image:Picture,link:Link2};
const labels={file:'文件',folder:'文件夹',image:'图片',link:'链接'};

function destination(target:Conversation,snapshot:Snapshot):Destination {
  const ids=target.group?snapshot.groups.find(g=>g.id===target.id)!.members.filter(id=>id!==snapshot.id):[target.id];
  return {target,label:targetLabel(target,snapshot),localId:snapshot.id,
    recipients:ids.map(id=>({id,label:peerLabel(id,snapshot)}))};
}

function stillValid(batch:Destination,snapshot:Snapshot) {
  const {target,localId,recipients}=batch;
  if(snapshot.id!==localId||!availableTarget(target,snapshot))return false;
  const group=snapshot.groups.find(g=>g.id===target.id);
  if(target.group!==Boolean(group))return false;
  if(group&&(group.title!==target.title||group.members.length!==recipients.length+1))return false;
  return recipients.every(({id,label})=>
    (!group||group.members.includes(id))&&peerLabel(id,snapshot)===label);
}

function webLink(raw:string):string {
  const value=raw.trim();
  if(value.length<=8192 && !/[\u0000-\u001f\u007f]/.test(value) && /^https?:\/\/[^\s\\]+$/i.test(value)){
    try{if(new URL(value).hostname)return value}catch{/* invalid URL */}
  }
  throw Error('请拖入一个完整的 HTTP 或 HTTPS 链接');
}

function readNative(event:Incoming):DropItem[] {
  if(event.error)throw Error(event.error);
  if(event.paths?.length){
    if(event.paths.length>32)throw Error('一次最多拖入 32 项，请分批发送。');
    return event.paths.map(path=>({path}));
  }
  if(event.image){
    if(event.image.bytes.length>limit)throw Error('图片超过 16 MiB，请作为文件拖入。');
    return [event.image];
  }
  return [{url:webLink(event.url||'')}];
}

function readBrowser(transfer:DataTransfer):Candidate[] {
  // Capture handles during the event. Delay reading file bytes until approval.
  if(transfer.files.length){
    const files=Array.from(transfer.files);
    if(files.length>32||files.reduce((n,f)=>n+f.size,0)>limit||
       Array.from(transfer.items).some(i=>i.webkitGetAsEntry?.()?.isDirectory))
      throw Error('大文件或目录请从资源管理器拖入，或使用附件按钮。');
    return files.map(file=>({file}));
  }
  const links=transfer.getData('text/uri-list').split(/\r?\n/)
    .map(x=>x.trim()).filter(x=>x&&!x.startsWith('#'));
  if(links.length>1)throw Error('一次请拖入一个网页链接。');
  return [{url:webLink(links[0]||transfer.getData('text/plain'))}];
}

function itemName(item:Candidate):string {
  if('url' in item)return item.url;
  if('path' in item)return item.path.split(/[\\/]/).filter(Boolean).at(-1)||item.path;
  return 'file' in item?item.file.name:item.name;
}

async function kindsOf(items:Candidate[]):Promise<Kind[]> {
  const paths=items.flatMap(item=>'path' in item?[item.path]:[]);
  if(paths.length){
    const types=await call<Kind[]>('inspect_drop_paths',{paths});
    if(!Array.isArray(types)||types.length!==items.length||types.some(k=>!['file','folder','image'].includes(k)))
      throw Error('未能识别所有拖入项，请重新拖入。');
    return types;
  }
  return items.map(item=>{
    if('url' in item)return 'link';
    if('file' in item)return item.file.type.startsWith('image/')||/\.(png|jpe?g|webp|gif|bmp|avif|heic|svg)$/i.test(item.file.name)?'image':'file';
    return 'image';
  });
}

// Only the confirmation handler can reach this function. Once approved, a
// batch keeps its original destination even after navigation or unmount.
async function enqueue(batch:Destination,items:DropItem[],report:(msg:string)=>void) {
  const conversation=batch.target.id;
  let sent=0,firstFailure='';
  report('正在准备发送至 '+batch.label+' · '+items.length+' 项');
  for(const item of items) {
    if(!stillValid(batch,useData.getState().snapshot)){firstFailure=changed;break}
    try {
      if('path' in item)await call('send_file',{conversation,path:item.path,keepCopy:true});
      else if('url' in item)await call('send_text',{conversation,text:item.url});
      else await call('send_pasted',{conversation,name:item.name,bytes:item.bytes});
      sent++;
    }catch(e){
      firstFailure ||= itemName(item).slice(0,50)+' · '+String(e);
    }
  }
  report(batch.label+' · 已加入发送队列 '+sent+'/'+items.length+(firstFailure?'。失败：'+firstFailure:''));
  await useData.getState().refresh();
}

function DropSummary({batch}:{batch:Batch}) {
  const {target,label,recipients,items,kinds}=batch;
  const TargetIcon=target.group?Users:MonitorSmartphone;
  return <>
    <div className="drop-recipient">
      <TargetIcon size={23} aria-hidden="true"/>
      <div><strong><bdi>{label}</bdi></strong>
        {target.group?<p>群聊 · {recipients.length} 台接收设备</p>:<p>设备 · {target.id.slice(-8).toUpperCase()}</p>}
      </div>
    </div>
    {target.group&&<ul className="drop-members" aria-label="接收设备">
      {recipients.map(peer=><li key={peer.id}><bdi>{peer.label}</bdi></li>)}
    </ul>}
    <ul className="quick-drop-list" aria-label="待确认内容">
      {items.map((item,i)=>{
        const kind=kinds?.[i];
        const Icon=kind?icons[kind]:FileText;
        const name=itemName(item);
        return <li key={i}>
          <Icon size={19} aria-hidden="true"/>
          <div><bdi>{name}</bdi>
            {'path' in item&&<small dir="ltr">{item.path}</small>}
          </div>
          <span>{kind?labels[kind]:'识别中'}</span>
        </li>
      })}
    </ul>
    {kinds?.includes('folder')&&<p className="drop-folder-note">文件夹将打包为 ZIP 发送。</p>}
  </>;
}

export function useQuickDrop(active:boolean,chats:Conversation[],snapshot:Snapshot,report:(text:string)=>void) {
  const [hover,setHover]=useState('');
  const [pending,setPending]=useState<Batch|null>(null);
  const preview=useRef<Preview['current']>(null);
  const latest=useRef({chats,snapshot});
  latest.current={chats,snapshot};
  const chain=useRef(Promise.resolve());
  // State alone updates too late to guard two drag bridges or same-tick clicks.
  // Each async continuation must still own this exact pending object.
  const gate=useRef<Batch|null>(null);
  const show=useCallback((batch:Batch|null)=>{gate.current=batch;setPending(batch)},[]);
  useLayoutEffect(()=>{
    if(!active){show(null);setHover('')}
    return ()=>{gate.current=null};
  },[active,show]);
  useLayoutEffect(()=>{
    const current=gate.current;
    if(current&&!current.error&&!stillValid(current,snapshot))show({...current,error:changed});
  },[snapshot,show]);

  async function confirm(batch:Batch) {
    if(gate.current!==batch||!batch.kinds||batch.checking||batch.error)return;
    const checking={...batch,checking:true};
    show(checking);
    try{
      const items:DropItem[]=[];
      for(const item of batch.items){
        if(gate.current!==checking)return;
        if('file' in item){
          const data=await item.file.arrayBuffer();
          if(gate.current!==checking)return;
          items.push({name:item.file.name,bytes:Array.from(new Uint8Array(data))});
        }else items.push(item);
      }
      // Reject a replaced path (e.g. a file becoming a folder) and stale
      // recipient state. A failed check leaves the batch unsent.
      const [fresh,kinds]=await Promise.all([call<Snapshot>('snapshot'),kindsOf(batch.items)]);
      if(gate.current!==checking)return;
      if(!stillValid(batch,fresh)||!stillValid(batch,useData.getState().snapshot))throw Error(changed);
      if(batch.kinds.some((k,i)=>k!==kinds[i]))throw Error('拖入项的类型发生变化，请重新拖入。');
      show(null);
      chain.current=chain.current.then(()=>enqueue(batch,items,report)).catch(e=>report(String(e)));
    }catch(e){
      if(gate.current===checking)show({...batch,error:e instanceof Error?e.message:String(e)});
    }
  }

  useEffect(()=>{
    if(!active||!native||android)return;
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
      if(gate.current||!p||event.type==='leave'||document.querySelector('[role="dialog"]'))return clear();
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
        if(!target){
          if(editor&&!transfer)editor(readNative(event));
          return;
        }
        const items=transfer?readBrowser(transfer):readNative(event);
        const batch:Batch={...destination(target,snapshot),items};
        show(batch);
        void kindsOf(items).then(kinds=>{
          if(gate.current===batch)show({...batch,kinds});
        }).catch(e=>{
          if(gate.current===batch)show({...batch,error:String(e)});
        });
      }catch(e){report(String(e))}
    }

    hold(getCurrentWebview().onDragDropEvent(e=>route(e.payload)));
    hold(listen<Incoming>('lanpeer://native-drop',e=>route(e.payload)));
    const drag=(e:DragEvent)=>{
      const transfer=e.dataTransfer;
      if(!transfer)return;
      if(gate.current||document.querySelector('[role="dialog"]')){
        e.preventDefault();
        transfer.dropEffect='none';
        clear();
        return;
      }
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
  },[active,report,show]);

  const cancel=()=>{if(gate.current?.items===pending?.items)show(null)};
  const confirmation=pending&&<Modal title="确认快捷发送"
      description={'共 '+pending.items.length+' 项，请核对接收方和内容。'} onClose={cancel}>
    <DropSummary batch={pending}/>
    {pending.error?<p className="inline-error" role="alert">{pending.error}</p>:
      pending.checking&&<p className="drop-folder-note" role="status">正在核对接收方和内容…</p>}
    <div className="dialog-footer">
      <button className="secondary" onClick={cancel}>取消</button>
      <button className="primary" disabled={!pending.kinds||!!pending.checking||!!pending.error}
              onClick={()=>void confirm(pending)}><Send size={17}/>确认发送</button>
    </div>
  </Modal>;
  return {hover,preview,confirmation};
}
