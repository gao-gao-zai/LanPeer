import {useEffect,useRef,useState,type HTMLAttributes} from 'react';
import {Check,Copy,Download,Forward,Trash2,X} from 'lucide-react';
import {open,save} from '@tauri-apps/plugin-dialog';
import {Avatar} from './Avatar';
import {Modal} from './Widgets';
import {android,call,native,useData} from './state';
import {usableAttachment} from './transferState';
import {availableTarget,targetLabel} from './chatTargets';
import type {MessageView,Snapshot} from './types';

type Selected=Map<string,MessageView>;
type Operation='delete'|'forward'|'save';
type Options={
  rows:MessageView[];
  snapshot:Snapshot;
  active:boolean;
  report:(text:string)=>void;
  forget:(ids:Set<string>)=>void;
};
const keyOf=(row:MessageView)=>row.message.id;
const byId=(rows:MessageView[])=>new Map(rows.map(row=>[keyOf(row),row]));
const isFile=(row:MessageView)=>Boolean(row.message.filename);
const messageLabel=(row:MessageView)=>row.message.filename||row.message.text;

export function useMessageSelection({rows,snapshot,active,report,forget}:Options) {
  // Keep the actual selected records across virtual row unmounts and history refreshes.
  const [picked,setPicked]=useState<Selected|null>(null);
  const [dialog,setDialog]=useState<'delete'|'forward'|null>(null);
  const [targetId,setTargetId]=useState('');
  const [deleteOwned,setDeleteOwned]=useState(false);
  const [progress,setProgress]=useState('');
  const busy=useRef(false);
  const anchor=useRef('');
  const enabled=picked!==null;
  const selected=Array.from(picked?.values()??[]).sort((a,b)=>a.rowId-b.rowId);
  const files=selected.filter(isFile);
  const incomplete=files.some(r=>!usableAttachment(r));
  const hasOwned=files.some(r=>r.owned&&r.localFile);
  const destinations=dialog==='forward'?snapshot.conversations.filter(c=>availableTarget(c,snapshot)):[];
  const target=destinations.find(c=>c.id===targetId);
  const all=rows.length>0&&rows.every(row=>picked?.has(keyOf(row)));

  function begin(row?:MessageView) {
    if(busy.current)return;
    anchor.current=row?keyOf(row):'';
    setPicked(byId(row?[row]:[]));
  }
  function exit() {
    if(busy.current)return;
    anchor.current='';
    setPicked(null);
    setDialog(null);
  }
  function toggle(row:MessageView,range=false) {
    if(busy.current)return;
    const next=new Map(picked);
    const id=keyOf(row);
    const start=range?rows.findIndex(r=>keyOf(r)===anchor.current):-1;
    if(start>=0) {
      const end=rows.findIndex(r=>keyOf(r)===id);
      for(const r of rows.slice(Math.min(start,end),Math.max(start,end)+1))next.set(keyOf(r),r);
    }else if(!next.delete(id))next.set(id,row);
    anchor.current=id;
    setPicked(next);
  }

  useEffect(()=>{
    if(!enabled||!active)return;
    const onKey=(e:KeyboardEvent)=>{
      if(e.isComposing||document.querySelector('[role=dialog]'))return;
      if(e.key==='Escape'){
        e.preventDefault();
        exit();
      }else if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='a'&&!busy.current &&
        !(e.target instanceof Element&&e.target.closest('input,textarea,[contenteditable=true]'))){
        e.preventDefault();
        setPicked(byId(rows));
      }
    };
    window.addEventListener('keydown',onKey);
    return ()=>window.removeEventListener('keydown',onKey);
  },[enabled,active,rows]);

  function rowProps(row:MessageView):HTMLAttributes<HTMLDivElement> {
    if(!enabled)return {
      onClickCapture:e=>{
        if(!(e.ctrlKey||e.metaKey)||e.target instanceof Element&&e.target.closest('button,video'))return;
        e.stopPropagation();e.preventDefault();begin(row);
      }
    };
    return {
      role:'checkbox',tabIndex:0,'aria-checked':!!picked?.has(keyOf(row)),
      'aria-label':messageLabel(row).slice(0,120),'aria-disabled':!!progress,
      onClick:e=>toggle(row,e.shiftKey),
      onKeyDown:e=>{
        if(e.key===' '||e.key==='Enter'){e.preventDefault();if(!e.repeat)toggle(row,e.shiftKey)}
      }
    };
  }

  async function copy() {
    const text=selected.map(messageLabel).join('\n');
    try {
      await navigator.clipboard.writeText(text);
      report(files.length?'已复制所选文本和附件名称':'已复制 '+selected.length+' 条消息');
      exit();
    }catch{report('无法访问剪贴板，已保留所选消息。')}
  }

  async function run(operation:Operation) {
    if(busy.current||!selected.length)return;
    if(operation==='forward'&&!target||operation!=='delete'&&incomplete)return;
    busy.current=true;
    const items=operation==='save'?files:selected;
    const done=new Set<string>();
    const failed:MessageView[]=[];
    let firstError='';
    try {
      setProgress('正在准备…');
      let directory:string|null=null;
      if(operation==='save'&&!android){
        directory=await open({directory:true,multiple:false,title:'选择附件保存位置'});
        if(!directory)return;
      }
      setDialog(null);
      for(const [i,row] of items.entries()){
        const id=keyOf(row);
        setProgress('处理中 '+(i+1)+' / '+items.length);
        try{
          if(operation==='delete'){
            await call('delete_message',{id,deleteOwnedFile:deleteOwned&&row.owned});
          }else if(operation==='save'){
            if(!usableAttachment(row))throw Error('本机没有此附件');
            if(android) {
              const path=await save({defaultPath:row.message.filename});
              if(!path){failed.push(...items.slice(i));firstError ||= '已停止保存';break}
              await call('save_attachment',{id,path});
            }else await call('save_attachment_to_folder',{id,directory});
          }else if(target) {
            const conversation=target.id;
            if(!availableTarget(target,useData.getState().snapshot))throw Error('目标设备不再可用');
            if(isFile(row))await call('forward_attachment',{conversation,id});
            else await call('send_text',{conversation,text:row.message.text});
          }
          done.add(id);
        }catch(e){
          failed.push(row);
          firstError ||= messageLabel(row).slice(0,28)+' · '+String(e);
        }
      }
      if(operation==='delete'&&done.size)forget(done);
      setPicked(failed.length?byId(failed):null);
      anchor.current='';
      const label=operation==='forward'?'已加入发送队列 · '+targetLabel(target!,snapshot):operation==='delete'?'已删除本地消息':'已保存附件';
      report(label+' '+done.size+'/'+items.length+(firstError?'。'+firstError:''));
      if(operation!=='save')await useData.getState().refresh();
    }catch(e){report(String(e))}
    finally{busy.current=false;setProgress('')}
  }

  const bar=enabled&&<>
    <div className="selection-bar" role="region" aria-label="所选消息操作">
      <div className="selection-count">
        <strong aria-live="polite">{progress||'已选 '+selected.length+' 条'+(incomplete?' · 含未就绪附件':'')}</strong>
        <button type="button" disabled={!!progress||!rows.length} onClick={()=>setPicked(all?new Map():byId(rows))}>
          {all?'清除选择':'全选已加载'}
        </button>
        <button type="button" aria-label="取消多选" disabled={!!progress} onClick={exit}><X size={18}/>取消</button>
      </div>
      <div className="selection-actions">
        <button disabled={!native||!selected.length||incomplete||!!progress} title={incomplete?'包含尚不可用的附件':undefined} onClick={()=>{setTargetId('');setDialog('forward')}}><Forward size={19}/>转发</button>
        <button title="复制文本与附件名称" disabled={!selected.length||!!progress} onClick={()=>void copy()}><Copy size={19}/>复制</button>
        <button disabled={!native||!files.length||incomplete||!!progress} onClick={()=>void run('save')}><Download size={19}/>保存附件</button>
        <button className="selection-delete" disabled={!native||!selected.length||!!progress} onClick={()=>{setDeleteOwned(false);setDialog('delete')}}><Trash2 size={19}/>删除</button>
      </div>
    </div>
    {dialog==='forward'&&<Modal title="转发消息" description={'将 '+selected.length+' 条消息按原顺序逐条发至所选会话，附件保留独立副本。'} onClose={()=>setDialog(null)}>
      <div className="pick-list">
        {destinations.map(c=><label key={c.id} className="pick-row">
          <Avatar id={c.id} name={c.title} group={c.group} size={34}/>
          <span>{targetLabel(c,snapshot)}{c.group?'（群聊）':''}</span>
          <input type="radio" name="forward-target" checked={targetId===c.id} onChange={()=>setTargetId(c.id)}/>
        </label>)}
        {!destinations.length&&<p>暂无可用会话，请先连接可信设备。</p>}
      </div>
      <div className="dialog-footer"><button className="secondary" onClick={()=>setDialog(null)}>取消</button>
        <button className="primary" disabled={!target||!!progress} onClick={()=>void run('forward')}>确认转发</button>
      </div>
    </Modal>}
    {dialog==='delete'&&<Modal title="删除所选消息" description={'将删除本机的 '+selected.length+' 条记录，对方设备上的内容不受影响。传输中的记录需要先取消传输。'} onClose={()=>setDialog(null)}>
      {hasOwned&&<label className="check-label"><input type="checkbox" checked={deleteOwned} onChange={e=>setDeleteOwned(e.target.checked)}/>同时删除 LanPeer 保存的附件副本</label>}
      <div className="dialog-footer"><button className="secondary" onClick={()=>setDialog(null)}>取消</button>
        <button className="danger" disabled={!!progress} onClick={()=>void run('delete')}>确认删除</button>
      </div>
    </Modal>}
  </>;
  function marker(row:MessageView) {
    return enabled&&<span className="selection-mark" aria-hidden="true">{picked.has(keyOf(row))&&<Check size={16} strokeWidth={3}/>}</span>;
  }
  return {enabled,begin,exit,bar,rowProps,marker};
}
export type MessageSelection=ReturnType<typeof useMessageSelection>;
