import {useRef,useState} from 'react';
import {Modal} from './Widgets';
import {call,useData} from './state';
import type {Offer,OutboxView} from './types';

type Props={recipient:string;report:(message:string)=>void};
export function Resend({task,recipient,report}:Props&{task:OutboxView}){
  const [open,setOpen]=useState(false);
  const [busy,setBusy]=useState(false);
  const running=useRef(false);
  const refresh=useData(s=>s.refresh);
  async function send(){
    if(running.current)return;
    running.current=true;
    setBusy(true);
    try{
      await call('resend_rejected',{id:task.messageId,peer:task.peerId});
      report('已向 '+recipient+' 重新发起请求');
      await refresh();
    }catch(e){report('未能重新发送 · '+String(e))}
    finally{setOpen(false);setBusy(false);running.current=false}
  }
  return <>
    <button className="text-button" onClick={()=>setOpen(true)}>重新发送</button>
    {open&&<Modal title="重新发送附件" description="对方已拒绝原请求。确认后将创建新请求，只发给以下设备，其他设备不会重复收到。" onClose={()=>{if(!running.current)setOpen(false)}}>
      <p className="decision-name"><strong>{recipient}</strong><br/>{task.name}</p>
      <div className="dialog-footer">
        <button className="secondary" disabled={busy} onClick={()=>setOpen(false)}>取消</button>
        <button className="primary" disabled={busy} onClick={()=>void send()}>{busy?'正在核对附件…':'确认重新发送'}</button>
      </div>
    </Modal>}
  </>
}

export function Abandon({offer,sender,decide}:{offer:Offer;sender:string;decide:(id:string,approve:boolean)=>Promise<void>}){
  const [open,setOpen]=useState(false);
  return <>
    <button className="text-button" onClick={()=>setOpen(true)}>放弃接收</button>
    {open&&<Modal title="放弃接收" description="将清除本机未完成的文件和断点。以后如需接收，请对方重新发送。正在传输的文件需先停止传输。" onClose={()=>setOpen(false)}>
      <p className="decision-name"><strong>{sender}</strong><br/>{offer.name}</p>
      <div className="dialog-footer">
        <button className="secondary" onClick={()=>setOpen(false)}>取消</button>
        <button className="danger" onClick={()=>{setOpen(false);void decide(offer.id,false)}}>确认放弃</button>
      </div>
    </Modal>}
  </>
}
