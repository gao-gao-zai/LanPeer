import type {MessageView,Offer,OutboxView,Snapshot,TransferState} from './types';

export type TransferTask={
  id:string;
  name:string;
  total:number;
  state:TransferState;
  outgoing:boolean;
  offer?:Offer;
  outbox?:OutboxView;
  rate?:number;
};
export type TransferIndex=Map<string,Map<string,TransferTask>>;
export const preparing=(state:TransferState)=>state.status==='preparing'||state.status==='packing';
export const final=(state:TransferState)=>state.status==='sent'||state.status==='received';
export function usableAttachment(row:MessageView){
  return Boolean(row.localFile&&(row.outgoing||!row.transfers?.some(s=>s.status!=='received')));
}

// A receiving peer's write acknowledgement is distinct from the sender's
// local byte counter. Never manufacture a remote measurement from the latter.
export function hasReceipt(task:TransferTask){
  const s=task.state;
  return task.outgoing&&s.live===true&&s.confirmed!=null&&Number.isFinite(s.confirmed);
}
export function measuredBytes(task:TransferTask){
  return hasReceipt(task)?task.state.confirmed!:task.state.bytes;
}
export function percent(bytes:number,total:number){
  if(!(total>0))return 0;
  return bytes>=total?100:Math.min(99,Math.max(0,Math.round(bytes/total*100)));
}

export function offerTask(o:Offer):TransferTask{
  return {id:o.id,name:o.name,total:o.size,outgoing:false,offer:o,
    state:o.transfer??{peerId:o.sender,status:o.status==='pending'?'waiting':o.status,
      bytes:o.received,confirmed:null,live:null,error:'',resuming:false}};
}
export function outboxTask(o:OutboxView):TransferTask{
  return {id:o.messageId,name:o.name,total:o.total,outgoing:true,outbox:o,
    state:o.transfer??{peerId:o.peerId,status:o.status,bytes:o.sent,
      confirmed:null,live:null,error:o.error,resuming:false}};
}

type Sample={at:number;bytes:number;remote:boolean;rate?:number};
let samples=new Map<string,Sample>();
export function transferIndex(snapshot:Snapshot,now:number){
  const index:TransferIndex=new Map();
  const next=new Map<string,Sample>();
  function add(task:TransferTask){
    const {state:s,id}=task;
    let peers=index.get(id);
    if(!peers){peers=new Map();index.set(id,peers)}
    peers.set(s.peerId,task);
    if(s.status!=='sending'&&s.status!=='receiving')return;
    const key=id+':'+s.peerId;
    const old=samples.get(key);
    const bytes=measuredBytes(task),remote=hasReceipt(task);
    const elapsed=old?now-old.at:0;
    // Never average across reconnects, resume offsets, sleep or source changes.
    if(old&&old.remote===remote&&bytes>=old.bytes&&elapsed>0&&elapsed<2500){
      if(elapsed<300||bytes===old.bytes&&elapsed<1600){
        next.set(key,old);
        task.rate=old.rate;
        return;
      }
      if(bytes>old.bytes){
        const rate=(bytes-old.bytes)*1000/elapsed;
        task.rate=old.rate?old.rate*.4+rate*.6:rate;
      }
    }
    next.set(key,{at:now,bytes,remote,rate:task.rate});
  }
  snapshot.offers.forEach(o=>add(offerTask(o)));
  snapshot.outbox.forEach(o=>add(outboxTask(o)));
  samples=next;
  return index;
}

// History retains all target identities, even after a peer completes and the
// live queue no longer lists that peer. Reconcile by ID, never array position.
export function tasksFor(row:MessageView,index:TransferIndex):TransferTask[]{
  const saved=row.transfers||[];
  const live=index.get(row.message.id);
  const tasks=new Map<string,TransferTask>();
  for(const state of saved){
    tasks.set(state.peerId,{id:row.message.id,name:row.message.filename,total:row.message.fileSize,
      outgoing:row.outgoing,state});
  }
  live?.forEach((current,id)=>{
    const old=tasks.get(id);
    if(current.outgoing!==row.outgoing||old&&(final(old.state)||old.state.status==='reissued'))return;
    if(!row.outgoing&&row.localFile)return;
    tasks.set(id,current);
  });
  return [...tasks.values()];
}
