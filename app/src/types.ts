export interface Peer {id:string;name:string;address:string;trusted:boolean}
export interface Group {id:string;title:string;owner:string;members:string[]}
export interface Conversation {id:string;title:string;group:boolean;last:string;updated:number}
export interface Message {id:string;sender:string;groupId:string;sentAt:number;text:string;filename:string;fileSize:number;fileHash:string;folderArchive:boolean}
export interface TransferState {peerId:string;status:string;bytes:number;confirmed:number|null;live:boolean|null;error:string;resuming:boolean}
export interface MessageView {transfers?:TransferState[];rowId:number;conversation:string;message:Message;localFile:string|null;owned:boolean;outgoing:boolean;delivered:number;recipients:number;rejected?:number;cancelled?:number;reissued?:number}
export interface Offer {transfer?:TransferState;id:string;sender:string;name:string;size:number;received:number;status:string}
export interface OutboxView {transfer?:TransferState;messageId:string;peerId:string;status:string;sent:number;error:string;name:string;total:number}
export interface Settings {name:string;autoReceive:boolean;maxReceiveBytes:number}
export interface Snapshot {transferRevision?:number;id:string;port:number;settings:Settings;peers:Peer[];groups:Group[];conversations:Conversation[];offers:Offer[];outbox:OutboxView[]}
export interface Discovery {id:string;name:string;address:string;port:number}
export interface PairPreview {id:string;name:string;address:string}
export type PairStatus='connecting'|'compare'|'waiting'|'paired'|'rejected'|'failed'|'expired';
export interface PairSession {id:string;peerId:string;peerName:string;address:string;incoming:boolean;status:PairStatus;code:string|null;error:string|null;expiresAt:number}
