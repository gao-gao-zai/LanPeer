import {useSyncExternalStore} from 'react';
import {call} from './state';

export type PendingAttachment={id:number;name:string;path?:string;bytes?:number[];preview?:string;size?:number};
type Batch={remaining:PendingAttachment[];keep:boolean;running:boolean};
const jobs=new Map<string,Batch>();
const changed=new Set<()=>void>();
function subscribe(listener:()=>void){
  changed.add(listener);
  return ()=>{changed.delete(listener)};
}
function publish(id:string,job?:Batch){
  jobs.delete(id);
  if(job)jobs.set(id,job);
  // Keep retries in memory only, bounded independently of the active jobs.
  let count=0,bytes=0;
  for(const [key,item] of Array.from(jobs).reverse()){
    if(item.running)continue;
    count++;
    bytes+=item.remaining.reduce((n,x)=>n+(x.bytes?.length||0),0);
    if(count>12||bytes>16*1024*1024)jobs.delete(key);
  }
  changed.forEach(notify=>notify());
}
export function useBatch(id:string){
  return useSyncExternalStore(subscribe,()=>jobs.get(id));
}
export function takeFailed(id:string){
  const job=jobs.get(id);
  if(job&&!job.running){publish(id);return job}
}

// The confirmed recipient stays fixed even if a different chat mounts.
export async function submitBatch(id:string,items:PendingAttachment[],keep:boolean){
  if(jobs.has(id))throw new Error('当前会话仍有待处理附件');
  let remaining=items;
  let firstError='';
  publish(id,{remaining,keep,running:true});
  for(const item of items){
    try{
      if(item.path)await call('send_file',{conversation:id,path:item.path,keepCopy:keep});
      else if(item.bytes)await call('send_pasted',{conversation:id,name:item.name,bytes:item.bytes});
      else throw new Error('附件内容不可用');
      remaining=remaining.filter(x=>x.id!==item.id);
      publish(id,{remaining,keep,running:true});
    }catch(e){firstError ||= item.name+' · '+String(e)}
  }
  publish(id,remaining.length?{remaining,keep,running:false}:undefined);
  return {firstError,count:(items.length-remaining.length)+'/'+items.length};
}
