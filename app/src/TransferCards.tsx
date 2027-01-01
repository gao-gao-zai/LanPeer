import {useId,useLayoutEffect,useRef,useState} from 'react';
import {CheckCheck,ChevronDown,Download,Pause,Play,RefreshCw,Send,X} from 'lucide-react';
import {peerLabel} from './chatTargets';
import {IconButton} from './Widgets';
import {Resend,Abandon} from './TransferDecisions';
import {call,useData,formatBytes} from './state';
import {useAppearance} from './Appearance';
import {final,hasReceipt,measuredBytes,percent,preparing,tasksFor,type TransferTask} from './transferState';
import type {MessageView,Snapshot,TransferState} from './types';

type Display={reduced:boolean;report:(s:string)=>void};

function stage(task:TransferTask){
  const {state:s,outgoing:out}=task;
  switch(s.status){
    case 'preparing':return out?'正在准备文件':'对方正在准备文件';
    case 'packing':return out?'正在打包文件夹':'对方正在打包文件夹';
    case 'queued':return out?(s.bytes?'等待续传':'等待连接'):'等待对方发送';
    case 'waiting':return out?'等待对方接收':'等待你接收';
    case 'approved':return out?'对方已接受':'已接受，等待传输';
    case 'sending':return s.resuming?'正在续传':'正在发送';
    case 'receiving':return s.resuming?'正在续传':'正在接收';
    case 'paused':return out?'已暂停':'对方已暂停';
    case 'interrupted':return '传输中断';
    case 'verifying':return out?'对方正在校验':'正在校验文件';
    case 'confirming':return '等待对方确认完成';
    case 'cancelled':return out?'已取消':'对方已取消';
    case 'rejected':return out?'对方拒绝':'已拒收';
    case 'failed':return '传输失败';
    case 'received':return '已接收并校验';
    case 'sent':return '已送达';
    case 'reissued':return '已重新发起';
    default:return '等待状态更新';
  }
}

function hint(s:TransferState,out:boolean){
  if(final(s))return '';
  if(s.error){
    if(s.error.includes('awaiting receiver approval'))return '';
    if(s.error.includes('exceeds receiver size limit'))return '超过接收大小上限';
    if(s.error.includes('disk space insufficient'))return out?'对方存储空间不足':'本机存储空间不足';
    if(s.error.includes('content hash mismatch'))return '文件校验未通过';
    if(s.error.includes('trust revoked'))return '设备信任已撤销';
    if(s.error.includes('peer offline'))return '对方暂时离线，将自动重试';
    if(s.error.includes('receiver declined'))return '';
    return s.error;
  }
  if(s.status==='interrupted')return s.bytes?'保留断点，等待重新连接':'等待重新连接';
  if(out&&s.status==='confirming')return '等待对方校验文件并回执';
  return '';
}
function rateLabel(task:TransferTask){
  const {rate,total}=task;
  const done=measuredBytes(task);
  if(!rate||!Number.isFinite(rate)||total<=done)return '';
  const seconds=Math.ceil((total-done)/rate);
  const eta=seconds>=3600?Math.ceil(seconds/3600)+' 小时':seconds>=60?Math.ceil(seconds/60)+' 分钟':seconds+' 秒';
  return formatBytes(rate)+'/s · 约剩 '+eta;
}

function ProgressLine({value,paused=false,reduced,label}:{value:number;paused?:boolean;reduced:boolean;label:string}){
 const ink=useRef<SVGPathElement>(null), nib=useRef<SVGCircleElement>(null);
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
 return <svg className={'sketch-progress traced-progress'+(paused?' paused':'')} role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(p)} viewBox="0 0 200 14" preserveAspectRatio="none"><path d={d} className="progress-track-line" fill="none" vectorEffect="non-scaling-stroke"/><defs><clipPath id={clipId}><rect ref={clip} x="0" y="0" width="0" height="14"/></clipPath></defs><path ref={ink} d={d} clipPath={'url(#'+clipId+')'} className="progress-ink" fill="none" vectorEffect="non-scaling-stroke"/><circle ref={nib} r="2.25" fill="var(--accent)" stroke="var(--paper)" strokeWidth=".6" vectorEffect="non-scaling-stroke"/></svg>
}


function TaskActions({task,peer,report}:{task:TransferTask;peer:string;report:Display['report']}){
  const refresh=useData(s=>s.refresh);
  const [busy,setBusy]=useState(false);
  const running=useRef(false);
  const {outbox,offer}=task;
  async function invoke(command:string,args:Record<string,unknown>){
    if(running.current)return;
    running.current=true;setBusy(true);
    try{
      await call(command,args);
      await refresh();
    }catch(e){report(String(e))}
    finally{running.current=false;setBusy(false)}
  }
  const decide=(id:string,approve:boolean)=>invoke('decide_offer',{id,approve});
  const control=(action:string)=>invoke('transfer_control',{id:task.id,peer:task.state.peerId,action});
  if(offer){
    if(offer.status==='pending'&&task.state.status==='waiting')return <div className="flow-actions">
      <button disabled={busy} className="secondary" onClick={()=>void decide(offer.id,false)}>拒绝</button>
      <button disabled={busy} className="primary compact" onClick={()=>void decide(offer.id,true)}>接收</button>
    </div>;
    if(offer.status==='approved'&&!['receiving','verifying'].includes(task.state.status))
      return <Abandon offer={offer} sender={peer} decide={decide}/>;
  }
  if(!outbox||['confirming','verifying'].includes(task.state.status))return null;
  if(outbox.status==='rejected'&&outbox.name)return <Resend task={outbox} recipient={peer} report={report}/>;
  if(!['sending','queued','paused','cancelled'].includes(outbox.status))return null;
  return <div className="flow-actions">
    {['sending','queued'].includes(outbox.status)&&
      <IconButton disabled={busy} title="暂停发送" onClick={()=>void control('pause')}><Pause size={17}/></IconButton>}
    {['paused','queued','cancelled'].includes(outbox.status)&&
      <IconButton disabled={busy} title={outbox.status==='paused'?'继续发送':'重新尝试发送'} onClick={()=>void control('resume')}><Play size={18}/></IconButton>}
    {outbox.status!=='cancelled'&&
      <IconButton disabled={busy} title="取消发送" onClick={()=>void control('cancel')}><X size={18}/></IconButton>}
  </div>;
}

function TaskBody({task,peer,reduced,report,showPeer=true}:Display&{task:TransferTask;peer:string;showPeer?:boolean}){
  const {state:s,total,outgoing:out}=task;
  const moving=['sending','receiving','verifying','confirming'].includes(s.status);
  const visible=total>0&&!preparing(s)&&!final(s)&&s.status!=='reissued'&&
    (moving||s.bytes>0||(!task.offer?.transfer&&!task.outbox?.transfer&&!['rejected','cancelled','failed'].includes(s.status)));
  const received=hasReceipt(task);
  const count=measuredBytes(task);
  const ratio=percent(count,total);
  const rate=rateLabel(task);
  const note=hint(s,out);
  return <section className="flow-detail" data-status={s.status} aria-label={(out?'发往 ':'来自 ')+peer}>
    <div className="flow-row">
      <div className="flow-ident">
        {showPeer&&<span>{out?'发往 ':'来自 '}<bdi>{peer}</bdi></span>}
        <strong>{final(s)&&<CheckCheck size={15}/>}{stage(task)}</strong>
      </div>
      {visible&&<b className="flow-percent">{ratio}%</b>}
      <TaskActions task={task} peer={peer} report={report}/>
    </div>
    {visible&&<>
      <ProgressLine value={ratio} reduced={reduced} paused={!moving} label={out?(received?'对方已写入':'本机已发出'):'本机已接收'}/>
      <div className="flow-metrics">
        <span>{out?(received?'对方已写入':'本机已发出'):'已接收'} {formatBytes(count)} / {formatBytes(total)}</span>
        {rate&&<span>{rate}</span>}
      </div>
      {received&&<small>本机已发出 {formatBytes(s.bytes)}</small>}
    </>}
    {s.live===false&&!final(s)&&<small>{out?'对方版本不支持实时回执，仅显示本机进度':'对方版本不支持实时回执'}</small>}
    {note&&<small className="flow-note">{note}</small>}
  </section>;
}

function groupSummary(tasks:TransferTask[],count:number){
  const delivered=tasks.filter(t=>t.state.status==='sent').length;
  const parts=[delivered+'/'+count+' 台已送达'];
  const active=tasks.filter(t=>!final(t.state));
  if(active.length){
    const counts=new Map<string,number>();
    for(const t of active){
      const label=stage(t);
      counts.set(label,(counts.get(label)||0)+1);
    }
    for(const [label,n] of counts)parts.push(n+' 台'+label);
  }
  return parts.join(' · ');
}
export function FileTransfer({row,snapshot,reduced,report}:Display&{row:MessageView;snapshot:Snapshot}){
  const index=useData(s=>s.transfers);
  const tasks=tasksFor(row,index);
  const [open,setOpen]=useState(false);
  const count=Math.max(tasks.length,row.recipients);
  const group=row.outgoing&&count>1;
  if(!tasks.length)return null;
  const body=(t:TransferTask)=><TaskBody key={t.state.peerId} task={t} peer={peerLabel(t.state.peerId,snapshot)}
      reduced={reduced} report={report}/>;
  if(!group)return <div className="inline-transfer live-transfer">{body(tasks[0])}</div>;
  const total=row.message.fileSize;
  const measurable=total>0&&tasks.length===count&&tasks.every(t=>final(t.state)||hasReceipt(t));
  const ratio=measurable?percent(tasks.reduce((n,t)=>n+(final(t.state)?total:measuredBytes(t)),0),total*count):0;
  return <div className="inline-transfer live-transfer">
    <button type="button" className="flow-group" aria-expanded={open} onClick={()=>setOpen(!open)}>
      <span><strong>{groupSummary(tasks,count)}</strong>
        <small>{open?'收起':'查看'}接收设备{measurable?' · 对方合计写入 '+ratio+'%':''}</small></span>
      <ChevronDown size={18}/>
    </button>
    {measurable&&ratio<100&&<ProgressLine value={ratio} reduced={reduced} label="各设备合计已写入"/>}
    {open&&<div className="flow-members">{tasks.map(body)}</div>}
  </div>;
}

export function Transfers({snapshot,reduced,report}:Display&{snapshot:Snapshot}){
  const refresh=useData(s=>s.refresh);
  const index=useData(s=>s.transfers);
  function card(task:TransferTask|undefined){
    if(!task)return null;
    const peer=peerLabel(task.state.peerId,snapshot);
    const Icon=task.outgoing?Send:Download;
    return <article className="transfer-card" key={task.id+task.state.peerId}>
      <div className="transfer-top">
        <span className="file-icon"><Icon size={20}/></span>
        <div><strong>{task.name||'消息'}</strong>
          <small>{task.outgoing?'发往 ':'来自 '}<bdi>{peer}</bdi>{task.total>0&&' · '+formatBytes(task.total)}</small>
        </div>
      </div>
      <TaskBody task={task} peer={peer} reduced={reduced} report={report} showPeer={false}/>
    </article>;
  }
  return <>
    <div className="page-heading"><div><h1>传输</h1><p>确认送达后可在聊天中查看文件。</p></div>
      <button className="secondary" onClick={()=>void refresh()}><RefreshCw size={16}/>刷新</button>
    </div>
    <div className="section-row"><h2>接收队列 <span className="count">{snapshot.offers.length}</span></h2></div>
    {snapshot.offers.map(o=>card(index.get(o.id)?.get(o.sender)))}
    {!snapshot.offers.length&&<div className="quiet-empty">没有待接收附件。</div>}
    <div className="section-row"><h2>发送队列 <span className="count">{snapshot.outbox.length}</span></h2></div>
    {snapshot.outbox.map(o=>card(index.get(o.messageId)?.get(o.peerId)))}
    {!snapshot.outbox.length&&<div className="quiet-empty"><CheckCheck size={18}/>没有待发送任务。</div>}
  </>;
}
