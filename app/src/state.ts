import {invoke, isTauri} from '@tauri-apps/api/core';
import {create} from 'zustand';
import type {Snapshot,Discovery,MessageView} from './types';
export const native = isTauri();
export const android = native && /Android/i.test(navigator.userAgent);
export async function call<T>(command:string,args?:Record<string,unknown>){if(!native)throw new Error('请在 LanPeer 桌面或 Android 应用中使用');return invoke<T>(command,args)}
export const empty:Snapshot={id:'',port:45455,settings:{name:'我的设备',autoReceive:true,maxReceiveBytes:8*1024**3},peers:[],groups:[],conversations:[],offers:[],outbox:[]};
type Data={snapshot:Snapshot;nearby:Discovery[];discoveryError:string|null;error:string|null;refresh:()=>Promise<void>;refreshDevices:()=>Promise<void>};
let busy=false;
export const useData=create<Data>((set)=>({snapshot:empty,nearby:[],discoveryError:null,error:null,refresh:async()=>{
  if(!native||busy)return;busy=true;
  try{set({snapshot:await call<Snapshot>('snapshot'),error:null})}catch(e){set({error:String(e)})}finally{busy=false}
},refreshDevices:async()=>{if(!native)return;try{const [nearby,discoveryError]=await call<[Discovery[],string|null]>('discoveries');set({nearby,discoveryError})}catch(e){set({error:String(e)})}}}));
export const formatBytes=(n:number)=>n>=1024**3?(n/1024**3).toFixed(2)+' GB':n>=1024**2?(n/1024**2).toFixed(1)+' MB':n>=1024?(n/1024).toFixed(1)+' KB':n+' B';
export function messageStatus(m:MessageView){if(!m.outgoing)return '';return m.delivered===m.recipients&&m.recipients>0?'已送达':m.delivered>0?`${m.delivered}/${m.recipients} 已送达`:'等待送达'}
export function time(t:number){return t?new Intl.DateTimeFormat('zh-CN',{hour:'2-digit',minute:'2-digit',hour12:false}).format(new Date(t)):''}
