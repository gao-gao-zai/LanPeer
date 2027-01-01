import {invoke, isTauri} from '@tauri-apps/api/core';
import {create} from 'zustand';
import {transferIndex,type TransferIndex} from './transferState';
import type {Snapshot,Discovery,MessageView} from './types';
export const native = isTauri();
export const android = native && /Android/i.test(navigator.userAgent);
export async function call<T>(command:string,args?:Record<string,unknown>){if(!native)throw new Error('请在 LanPeer 桌面或 Android 应用中使用');if(['send_file','send_pasted','forward_attachment','resend_rejected'].includes(command))window.dispatchEvent(new Event('lanpeer:attachment-start'));return invoke<T>(command,args)}
export const empty:Snapshot={id:'',port:45455,settings:{name:'我的设备',autoReceive:true,maxReceiveBytes:8*1024**3},peers:[],groups:[],conversations:[],offers:[],outbox:[]};
type Data={snapshot:Snapshot;transfers:TransferIndex;historyEpoch:number;nearby:Discovery[];discoveryError:string|null;error:string|null;refresh:()=>Promise<void>;refreshDevices:()=>Promise<void>};
let busy=false;
let lastHistory=0;
function membershipChanged(prev:TransferIndex,now:TransferIndex){
  if(prev.size!==now.size)return true;
  for(const [key,tasks] of now){
    const old=prev.get(key);
    if(!old||old.size!==tasks.size)return true;
    for(const [id,task] of tasks){
      const prior=old.get(id);
      if(!prior||prior.name!==task.name||prior.total!==task.total||
         (prior.outbox?.status==='preview')!==(task.outbox?.status==='preview')||
         (prior.offer?.status==='preview')!==(task.offer?.status==='preview'))return true;
    }
  }
  return false;
}
export const useData=create<Data>((set)=>({snapshot:empty,transfers:new Map(),historyEpoch:0,nearby:[],discoveryError:null,error:null,refresh:async()=>{
  if(!native||busy)return;busy=true;
  try{
    const snapshot=await call<Snapshot>('snapshot');
    const now=performance.now(),transfers=transferIndex(snapshot,now);
    set(prev=>{
      // Progress reuses the live queue. Re-read message bodies only on a
      // topology change, terminal update or regular history refresh.
      const changed=now-lastHistory>=950||membershipChanged(prev.transfers,transfers)||
        (snapshot.transferRevision!==prev.snapshot.transferRevision&&now-lastHistory>=500);
      if(changed)lastHistory=now;
      return {snapshot,transfers,historyEpoch:prev.historyEpoch+Number(changed),error:null};
    });
  }catch(e){set({error:String(e)})}finally{busy=false}
},refreshDevices:async()=>{if(!native)return;try{const [nearby,discoveryError]=await call<[Discovery[],string|null]>('discoveries');set({nearby,discoveryError})}catch(e){set({error:String(e)})}}}));
export const formatBytes=(n:number)=>n>=1024**3?(n/1024**3).toFixed(2)+' GB':n>=1024**2?(n/1024**2).toFixed(1)+' MB':n>=1024?(n/1024).toFixed(1)+' KB':n+' B';
export function messageStatus(m:MessageView){
  if(!m.outgoing)return '';
  if(m.delivered===m.recipients&&m.recipients>0)return '已送达';
  if(m.recipients<=1){
    if(m.rejected)return '对方已拒绝';
    if(m.reissued)return '已重新发起';
    if(m.cancelled)return '已取消';
    return '等待送达';
  }
  const parts=[m.delivered+'/'+m.recipients+' 已送达'];
  if(m.rejected)parts.push(m.rejected+' 拒绝');
  if(m.cancelled)parts.push(m.cancelled+' 取消');
  if(m.reissued)parts.push(m.reissued+' 已重发');
  return parts.join(' · ');
}
export function time(t:number){return t?new Intl.DateTimeFormat('zh-CN',{hour:'2-digit',minute:'2-digit',hour12:false}).format(new Date(t)):''}
