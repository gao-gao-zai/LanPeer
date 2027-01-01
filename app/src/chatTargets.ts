import type {Conversation,Snapshot} from './types';

// Display the same disambiguator in the list, confirmation dialog and result.
export function targetLabel(target:Conversation, snapshot:Snapshot) {
  const sameName=snapshot.conversations.some(c=>c.id!==target.id && c.title===target.title)
    || snapshot.peers.some(p=>p.id!==target.id && p.name===target.title);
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
