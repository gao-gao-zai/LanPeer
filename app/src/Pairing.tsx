import {useState,useEffect,useRef,useCallback} from 'react';
import {AlertCircle,Check,ChevronRight,Clock,Link2,MonitorSmartphone,RefreshCw,ShieldCheck,UserRoundPlus,WifiOff} from 'lucide-react';
import {Avatar} from './Avatar';
import './pairing.css';
import {call,native,useData} from './state';
import type {Discovery,PairSession} from './types';

export function displayDeviceName(id:string,name:string,devices:{id:string;name:string}[]){
  const duplicate=devices.some(d=>d.id!==id&&d.name.trim().toLocaleLowerCase()===name.trim().toLocaleLowerCase());
  return duplicate&&id?`${name} · ${id.slice(-4).toUpperCase()}`:name
}
export const pairActive=(s:PairSession)=>s.status==='connecting'||s.status==='compare'||s.status==='waiting';
const canDecline=(s:PairSession)=>s.status==='connecting'||s.status==='compare';
const validCode=(code:string|null):code is string=>typeof code==='string'&&/^\d{6}$/.test(code);
type Target={expectedId:string;address:string;port:number;name:string};

export function usePairingController(){
  const [sessions,setSessions]=useState<PairSession[]>([]);
  const [selectedId,setSelectedId]=useState<string|null>(null);
  const [starting,setStarting]=useState<Target|null>(null);
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState('');
  const [pollError,setPollError]=useState('');
  const sessionsRef=useRef(sessions);const chosen=useRef<string|null>(null);
  const generation=useRef(0);const revision=useRef(0);const polling=useRef(false);const operating=useRef(false);
  const store=useCallback((next:PairSession[])=>{sessionsRef.current=next;setSessions(next)},[]);
  const select=useCallback((id:string|null)=>{chosen.current=id;setSelectedId(id)},[]);
  const merge=useCallback((session:PairSession)=>{revision.current++;store([...sessionsRef.current.filter(s=>s.id!==session.id),session])},[store]);
  const refresh=useCallback(async()=>{
    if(!native||polling.current)return;
    polling.current=true;const rev=revision.current;
    try{
      const result=await call<PairSession[]>('pairing_sessions');
      if(!Array.isArray(result))throw new Error('本地配对服务返回了无效状态');
      if(rev===revision.current){store(result);setPollError('')}
    }catch(e){setPollError(String(e))}
    finally{polling.current=false}
  },[store]);
  useEffect(()=>{if(!native)return;void refresh();const t=window.setInterval(()=>void refresh(),650);return()=>clearInterval(t)},[refresh]);
  const reset=useCallback(()=>{generation.current++;select(null);setStarting(null);setError('')},[select]);
  const open=useCallback((session:PairSession)=>{generation.current++;select(session.id);setStarting(null);setError('')},[select]);
  const start=useCallback(async(target:Target)=>{
    if(!native||operating.current)return;
    // Reuse a live local request instead of launching multiple attempts with a rapid tap.
    const existing=target.expectedId&&sessionsRef.current.find(s=>s.peerId===target.expectedId&&pairActive(s));
    if(existing){open(existing);return}
    operating.current=true;setBusy(true);setError('');setStarting(target);select(null);
    const attempt=++generation.current;
    try{
      const session=await call<PairSession>('start_pairing',{expectedId:target.expectedId,address:target.address,port:target.port});
      // Closing while the IPC start was in flight must not create an orphan confirmation prompt.
      if(attempt!==generation.current){
        if(canDecline(session))await call('decide_pairing',{sessionId:session.id,accept:false});
        return;
      }
      merge(session);select(session.id);
    }catch(e){if(attempt===generation.current)setError(String(e))}
    finally{if(attempt===generation.current)setStarting(null);operating.current=false;setBusy(false);void refresh()}
  },[merge,open,refresh,select]);
  const decide=useCallback(async(accept:boolean)=>{
    const session=sessionsRef.current.find(s=>s.id===chosen.current);
    if(!native||operating.current||!session||!canDecline(session))return false;
    if(accept&&(session.status!=='compare'||!validCode(session.code)||session.expiresAt<=Date.now()))return false;
    operating.current=true;setBusy(true);setError('');
    try{
      await call('decide_pairing',{sessionId:session.id,accept});
      // A successful local decision may be reflected before the next poll; never mark trust here.
      const current=sessionsRef.current.find(s=>s.id===session.id);
      if(current&&canDecline(current))merge({...current,status:accept?'waiting':'rejected'});
      return true;
    }catch(e){setError(String(e));return false}
    finally{operating.current=false;setBusy(false);void refresh()}
  },[merge,refresh]);
  const dismiss=useCallback(async()=>{
    const session=sessionsRef.current.find(s=>s.id===chosen.current);
    if(session&&canDecline(session)){
      if(operating.current||!await decide(false))return false;
    }else if(session&&operating.current)return false;
    // Once the local user has accepted, the final verdict may already be in flight.
    // Closing a waiting screen hides it, not an attempted revocation of a completed decision.
    reset();return true
  },[decide,reset]);
  const session=sessions.find(s=>s.id===selectedId);
  return {sessions,session,selectedId,starting,busy,error,pollError,refresh,reset,open,start,decide,dismiss};
}
export type PairingController=ReturnType<typeof usePairingController>;

export function NearbyPairing({controller,onLegacy,onChat}:{controller:PairingController;onLegacy:()=>void;onChat:(id:string)=>void}){
  const nearby=useData(s=>s.nearby);const snapshot=useData(s=>s.snapshot);
  const discoveryError=useData(s=>s.discoveryError);const refreshDevices=useData(s=>s.refreshDevices);
  const [scanning,setScanning]=useState(false);
  const [manual,setManual]=useState(false);
  const [address,setAddress]=useState('');const [port,setPort]=useState('45455');
  async function scan(){
    setScanning(true);
    try{await refreshDevices();await controller.refresh()}finally{setScanning(false)}
  }
  useEffect(()=>{void refreshDevices()},[refreshDevices]);
  const pending=nearby.filter(d=>d.id!==snapshot.id&&!snapshot.peers.some(p=>p.id===d.id&&p.trusted));
  const known=nearby.filter(d=>snapshot.peers.some(p=>p.id===d.id&&p.trusted));
  const labels=[{id:snapshot.id,name:snapshot.settings.name},...nearby.filter(d=>d.id!==snapshot.id)];
  const other=controller.sessions.filter(s=>s.incoming&&pairActive(s));
  const request=(d:Discovery)=>void controller.start({expectedId:d.id,address:d.address,port:d.port,name:displayDeviceName(d.id,d.name,labels)});
  return <>
    <div className="pair-local"><Avatar id={snapshot.id} name={snapshot.settings.name} size={38}/><div><small>本机</small><strong>{displayDeviceName(snapshot.id,snapshot.settings.name,labels)}</strong></div><span><MonitorSmartphone size={17}/> 同一局域网</span></div>
    {other.length>0&&<section className="pair-requests" aria-label="收到的配对请求">{other.map(s=><button className="pair-request-row" key={s.id} onClick={()=>controller.open(s)} disabled={controller.busy}><UserRoundPlus size={19}/><span><strong>{s.peerName||'另一台设备'}</strong><small>请求与你配对</small></span><ChevronRight size={18}/></button>)}</section>}
    <div className="section-row pair-nearby-heading"><h3>附近设备 <span className="count">{pending.length+known.length}</span></h3><button className="text-button" disabled={!native||scanning||controller.busy} onClick={()=>void scan()}><RefreshCw size={15} className={scanning?'pair-spinner':''}/>{scanning?'刷新中':'刷新'}</button></div>
    {pending.length>0||known.length>0?<div className="pair-nearby-list" aria-label="附近设备">
      {pending.map(d=><div className="nearby-row" key={d.id}><Avatar id={d.id} name={d.name} size={40}/><div><strong>{displayDeviceName(d.id,d.name,labels)}</strong><small>附近可连接 · 尚未验证</small></div><button className="primary" disabled={!native||controller.busy} onClick={()=>request(d)} aria-label={`连接 ${displayDeviceName(d.id,d.name,labels)}`}>连接</button></div>)}
      {known.map(d=><div className="nearby-row" key={d.id}><Avatar id={d.id} name={d.name} size={40}/><div><strong>{snapshot.peers.find(p=>p.id===d.id)?.name||d.name}</strong><small className="pair-trusted"><ShieldCheck size={12}/> 已信任</small></div><button className="secondary" onClick={()=>onChat(d.id)}>打开</button></div>)}
    </div>:<div className="pair-discovery-empty"><WifiOff size={28} strokeWidth={1.5}/><strong>{native?'暂未发现其他设备':'预览模式不可查找设备'}</strong><p>{native?'保持两台设备处于同一 Wi-Fi 或局域网，并在对方打开 LanPeer。':'请安装并启动 LanPeer，在真实局域网中查找设备。'}</p>{native&&<small className="pair-help">若 Windows 防火墙询问，请仅允许专用网络访问；部分 Wi-Fi 会隔离设备，可切换同一可互访的网络。</small>}</div>}
    {discoveryError&&<div className="pair-discovery-hint">附近发现暂时不可用。可刷新，或在高级连接中输入地址。<details><summary>诊断信息</summary><small>{discoveryError}</small></details></div>}
    {(controller.error||controller.pollError)&&<div className="inline-error" role="alert">{controller.error||controller.pollError}</div>}
    <details className="pair-advanced" open={manual} onToggle={e=>setManual(e.currentTarget.open)}>
      <summary>高级连接 <span>未发现设备或旧版本</span></summary>
      <p>已知对方地址时，可直接发出同样的六位码配对请求。旧版本才需要手动交换完整设备身份。</p>
      <label className="field">对方局域网 IP<input value={address} onChange={e=>setAddress(e.target.value)} placeholder="192.168.1.20" autoCapitalize="none" spellCheck={false}/></label>
      <label className="field">端口<input type="number" inputMode="numeric" min="1" max="65535" value={port} onChange={e=>setPort(e.target.value)}/></label>
      <button className="secondary" disabled={!native||controller.busy||!address.trim()||!Number.isInteger(Number(port))||Number(port)<1||Number(port)>65535} onClick={()=>void controller.start({expectedId:'',address:address.trim(),port:Number(port),name:'指定设备'})}><Link2 size={17}/>按地址连接</button>
      <button className="text-button pair-legacy-link" onClick={onLegacy}>旧版手动配对 <ChevronRight size={15}/></button>
    </details>
  </>
}
export function PairSessionBody({controller,onClose}:{controller:PairingController;onClose:()=>void}){
  const {session,starting,busy,error,pollError,selectedId}=controller;
  const [now,setNow]=useState(Date.now);
  useEffect(()=>{const id=window.setInterval(()=>setNow(Date.now()),1000);return()=>clearInterval(id)},[]);
  const remaining=session?Math.max(0,Math.ceil((session.expiresAt-now)/1000)):0;
  const snapshot=useData(s=>s.snapshot);const nearby=useData(s=>s.nearby);
  const rawName=session?.peerName||starting?.name||nearby.find(d=>d.id===session?.peerId)?.name||'另一台设备';
  const peerName=displayDeviceName(session?.peerId||starting?.expectedId||'',rawName,[{id:snapshot.id,name:snapshot.settings.name},...nearby.filter(d=>d.id!==snapshot.id)]);
  const phase=session?.status??(starting?'connecting':'failed');
  const live=session&&pairActive(session);
  const showCode=(phase==='compare'||phase==='waiting')&&validCode(session?.code??null);
  const pendingResult=phase==='paired';
  const terminal=phase==='failed'||phase==='expired'||phase==='rejected';
  const localTrust=Boolean(session?.peerId&&snapshot.peers.some(p=>p.id===session.peerId&&p.trusted));
  const message=phase==='connecting'?'正在建立安全连接，请保持两台设备上的 LanPeer 开启。':phase==='waiting'?'你已确认数字一致，等待另一台设备确认。':phase==='compare'?'请直接查看对方设备屏幕，确认显示的六位数字完全一致。':phase==='paired'?'配对成功，正在打开聊天。':phase==='rejected'?'本次配对已取消或被拒绝，未建立新的信任。':phase==='expired'?'本次配对已超时，请重新发起。':selectedId&&!session?'配对请求已结束或不可用，请重新发起。':'无法完成这次配对，请稍后重试。';
  return <div className="pair-session">
    <div className="pair-session-peer"><Avatar id={session?.peerId||starting?.expectedId||peerName} name={peerName} size={52}/><div><strong>{peerName}</strong><small>{session?.incoming?'收到配对请求':'连接设备'} · {phase==='compare'||phase==='waiting'?'身份待核对':phase==='paired'?'已完成核对':'安全连接'}</small></div></div>
    {showCode?<div className="pair-code-paper" aria-label="六位配对码"><div><ShieldCheck size={19}/> 核对配对码</div><output aria-label="配对码">{session!.code!.slice(0,3)} <span>{session!.code!.slice(3)}</span></output><small>双方屏幕应显示同一个数字</small><svg className="pair-code-ink" viewBox="0 0 280 12" preserveAspectRatio="none" aria-hidden="true"><path d="M3 9 C41 3 70 8 105 6 S180 5 214 7 S260 3 277 5" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" vectorEffect="non-scaling-stroke"/></svg></div>:<div className={'pair-status-symbol '+(pendingResult?'ok':'')}>{pendingResult?<ShieldCheck size={42} strokeWidth={1.5}/>:terminal?<AlertCircle size={37} strokeWidth={1.5}/>:<MonitorSmartphone size={42} strokeWidth={1.5}/>}</div>}
    <p className="pair-message" role="status">{(phase==='failed'||phase==='expired')&&localTrust?'本机已有可信记录，但未确认对方完成。请检查对方的设备列表。':message}</p>
    {live&&<p className="pair-expiry"><Clock size={14}/>{remaining>0?`约 ${remaining} 秒后过期`:'等待本地服务确认请求状态'}</p>}
    {phase==='compare'&&<p className="pair-safety-note">数字不同、对方未显示配对码，或不认识这台设备时，请选择“不一致”。不要通过聊天转发配对码。</p>}
    {(error||session?.error||pollError)&&<div className="inline-error" role="alert">{error||session?.error||pollError}</div>}
    <div className="dialog-footer pair-footer">
      {phase==='compare'?<><button className="secondary" disabled={busy} onClick={()=>void controller.decide(false)}>不一致 / 拒绝</button><button className="primary" disabled={busy||remaining===0||!showCode} onClick={()=>void controller.decide(true)}><Check size={17}/>数字一致，确认</button></>:phase==='connecting'?<button className="secondary" onClick={onClose}>取消</button>:phase==='waiting'?<button className="secondary" onClick={onClose}>暂时关闭</button>:pendingResult?<button className="secondary" onClick={onClose}>关闭</button>:<button className="primary" onClick={()=>controller.reset()}>返回附近设备</button>}
    </div>
  </div>
}
export function PairNotice({session,count,onOpen}:{session:PairSession;count:number;onOpen:()=>void}){
  const snapshot=useData(s=>s.snapshot);const nearby=useData(s=>s.nearby);
  const name=displayDeviceName(session.peerId,session.peerName||'另一台设备',[{id:snapshot.id,name:snapshot.settings.name},...nearby.filter(d=>d.id!==snapshot.id)]);
  return <div className="pair-notice" role="status"><span className="pair-notice-icon"><UserRoundPlus size={19}/></span><div><strong>{session.incoming?'收到设备配对请求':'配对进行中'}{count>1?` · ${count} 项`:''}</strong><small>{name} · {session.status==='waiting'?'等待对方确认':session.status==='connecting'?'正在建立连接':'等待核对数字'}</small></div><button className="primary" onClick={onOpen}>查看 <ChevronRight size={16}/></button></div>
}
