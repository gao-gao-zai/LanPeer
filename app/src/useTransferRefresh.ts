import {useEffect} from 'react';
import {listen} from '@tauri-apps/api/event';
import {android,native,useData} from './state';

// One scheduler for all open chats and the transfer center. Native change
// notifications are hints, not evidence of receipt. Coalesce bursts and
// always re-read the database. The timer also handles old / missed events.
export function useTransferRefresh(){
  const refresh=useData(s=>s.refresh);
  useEffect(()=>{
    if(!native)return;
    let disposed=false,running=false,requested=false;
    let timer:number|undefined,scheduled=Infinity,last=-Infinity;
    let unsubscribe:(()=>void)|undefined;
    const lowPower=()=>android||document.documentElement.dataset.motion==='limited';
    function schedule(delay:number){
      if(disposed||document.hidden)return;
      const now=performance.now();
      const due=Math.max(last+(lowPower()?480:300),now+delay);
      if(scheduled<=due)return;
      clearTimeout(timer);
      scheduled=due;
      timer=window.setTimeout(tick,Math.max(0,due-now));
    }
    function changed(){
      if(running)requested=true;
      else schedule(70);
    }
    async function tick(){
      scheduled=Infinity;
      if(disposed||document.hidden||running)return;
      last=performance.now();
      running=true;
      await refresh();
      running=false;
      const {snapshot}=useData.getState();
      const moving=snapshot.offers.some(o=>o.transfer?.status==='receiving')||
        snapshot.outbox.some(o=>o.status==='sending');
      schedule(requested?70:moving?(lowPower()?650:450):1000);
      requested=false;
    }
    const visibility=()=>{
      if(document.hidden){clearTimeout(timer);scheduled=Infinity}
      else {last=-Infinity;void tick()}
    };
    void listen('lanpeer://transfer-changed',changed).then(stop=>{
      if(disposed)stop();else unsubscribe=stop;
    }).catch(()=>{/* Timed refresh remains available. */});
    document.addEventListener('visibilitychange',visibility);
    window.addEventListener('lanpeer:attachment-start',changed);
    void tick();
    return ()=>{
      disposed=true;clearTimeout(timer);unsubscribe?.();
      document.removeEventListener('visibilitychange',visibility);
      window.removeEventListener('lanpeer:attachment-start',changed);
    };
  },[refresh]);
}
