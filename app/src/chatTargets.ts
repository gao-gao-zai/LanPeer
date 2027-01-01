import type {Conversation,Snapshot} from './types';

const normalized=(s:string)=>s.trim().toLocaleLowerCase();
export function peerLabel(id:string,snapshot:Snapshot) {
  const peer=snapshot.peers.find(p=>p.id===id);
  return peer?targetLabel({id,title:peer.name},snapshot):id.slice(0,10);
}

// Display the same disambiguator in the list, confirmation dialog and result.
export function targetLabel(target:Pick<Conversation,'id'|'title'>, snapshot:Snapshot) {
  const name=normalized(target.title);
  const sameName=snapshot.conversations.some(c=>c.id!==target.id&&normalized(c.title)===name)
    || snapshot.peers.some(p=>p.id!==target.id&&normalized(p.name)===name)
    || (snapshot.id!==target.id&&normalized(snapshot.settings.name)===name);
  return sameName?target.title+' · '+target.id.slice(-4).toUpperCase():target.title;
}

export function availableTarget(target:Conversation, snapshot:Snapshot) {
  const trusted=(id:string)=>snapshot.peers.some(p=>p.id===id&&p.trusted);
  if(!target.group)return trusted(target.id);
  const group=snapshot.groups.find(g=>g.id===target.id);
  return Boolean(group && group.members.includes(snapshot.id) &&
    group.members.some(id=>id!==snapshot.id) &&
    group.members.every(id=>id===snapshot.id||trusted(id)));
}
