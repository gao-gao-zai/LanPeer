import {useCallback,useEffect,useRef,useState,type MouseEvent} from 'react';
import {getCurrentWindow} from '@tauri-apps/api/window';
import {native,android} from './state';

const desktop=native&&!android;
type Unlisten=()=>void;

/** Native chrome for the one trusted local WebView. No screen geometry is fabricated in JS. */
export function useWindowChrome(report?:(message:string)=>void){
 const [maximized,setMaximized]=useState(false);
 const mounted=useRef(false),querySeq=useRef(0),toggleBusy=useRef(false);
 const showError=useCallback((error:unknown)=>{
   const message='窗口操作失败：'+String(error instanceof Error?error.message:error);
   if(report)report(message);else console.warn(message);
 },[report]);
 const sync=useCallback(async()=>{
   if(!desktop||!mounted.current)return;
   const token=++querySeq.current;
   try{
     const current=await getCurrentWindow().isMaximized();
     if(mounted.current&&token===querySeq.current)setMaximized(current===true);
   }catch(e){if(mounted.current&&token===querySeq.current)showError(e)}
 },[showError]);
 useEffect(()=>{
   if(!desktop)return;
   mounted.current=true;
   const w=getCurrentWindow();
   const listeners:Unlisten[]=[];
   let disposed=false,timer:ReturnType<typeof setTimeout>|undefined;
   const schedule=()=>{if(disposed||timer!==undefined)return;timer=setTimeout(()=>{timer=undefined;void sync()},64)};
   const register=(promise:Promise<Unlisten>)=>{void promise.then(fn=>{if(disposed)fn();else listeners.push(fn)}).catch(e=>{if(!disposed)showError(e)})};
   void sync();
   register(w.onResized(schedule));
   register(w.onScaleChanged(schedule));
   register(w.onFocusChanged(schedule));
   return()=>{
     disposed=true;mounted.current=false;querySeq.current++;
     if(timer!==undefined)clearTimeout(timer);
     listeners.forEach(fn=>fn());
   };
 },[sync,showError]);
 useEffect(()=>{
   if(!desktop)return;
   document.documentElement.dataset.windowMaximized=maximized?'true':'false';
   return()=>{delete document.documentElement.dataset.windowMaximized};
 },[maximized]);
 const toggleMaximize=useCallback(async()=>{
   if(!desktop||toggleBusy.current)return;
   toggleBusy.current=true;
   try{await getCurrentWindow().toggleMaximize();await sync()}
   catch(e){showError(e)}
   finally{toggleBusy.current=false}
 },[sync,showError]);
 const drag=useCallback((event:MouseEvent<HTMLElement>)=>{
   if(!desktop||event.button!==0||event.buttons!==1)return;
   // data-tauri-drag-region only handles its exact target. A guarded
   // delegated handler also covers logo SVG/path/text and spacer children.
   const target=event.target;
   if(!(target instanceof Element)||target.closest('button,a,input,textarea,select,nav,[role="button"],[data-no-window-drag]'))return;
   event.preventDefault();
   if(event.detail===2){void toggleMaximize();return}
   if(event.detail>2)return;
   void getCurrentWindow().startDragging().catch(showError);
 },[toggleMaximize,showError]);
 const minimize=useCallback(()=>{if(desktop)void getCurrentWindow().minimize().catch(showError)},[showError]);
 const close=useCallback(()=>{if(desktop)void getCurrentWindow().close().catch(showError)},[showError]);
 return {desktop,maximized,drag,toggleMaximize,minimize,close};
}
