import type {ReactNode} from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import {X} from 'lucide-react';

export function IconButton({title,children,onClick,disabled=false,className=''}:{title:string;children:ReactNode;onClick?:()=>void;disabled?:boolean;className?:string}){return <button className={'icon-button '+className} aria-label={title} title={title} type="button" onClick={onClick} disabled={disabled}>{children}</button>}
export function Modal({title,description,children,onClose,wide=false}:{title:string;description:string;children:ReactNode;onClose:()=>void;wide?:boolean}){return <Dialog.Root open onOpenChange={v=>{if(!v)onClose()}}><Dialog.Portal><Dialog.Overlay className="overlay"/><Dialog.Content className={'dialog '+(wide?'wide':'')} onOpenAutoFocus={e=>{if(matchMedia('(max-width:699px)').matches)e.preventDefault()}}><div className="dialog-head"><Dialog.Title>{title}</Dialog.Title><Dialog.Close asChild><IconButton title="关闭"><X size={20}/></IconButton></Dialog.Close></div><Dialog.Description className="muted dialog-description">{description}</Dialog.Description>{children}</Dialog.Content></Dialog.Portal></Dialog.Root>}
