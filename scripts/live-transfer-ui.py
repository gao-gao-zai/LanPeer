"""Transfer card acceptance on the production renderer with synthetic Tauri IPC.
Build app/dist first, then run python3 scripts/live-transfer-ui.py.
Use CHROMIUM_PATH and LANPEER_UI_QA_DIR as in chat-actions-regression.py.
The transport, disk, and paired devices are deliberately not part of this UI test.
"""
import os
from pathlib import Path
import runpy

from playwright.sync_api import expect, sync_playwright

qa = runpy.run_path(str(Path(__file__).with_name('chat-actions-regression.py')))
button, chat, run, shot = [qa[k] for k in ('button', 'chat', 'run', 'shot')]
PHONE, GROUP, LAPTOP = [qa[k] for k in ('PHONE', 'GROUP', 'LAPTOP')]

# This adapter changes progress and revision independently of the history
# cursor. A completed receiver gains a local path only on the final receipt.
FIXTURE = r"""incoming=>{
  const api=window.__TAURI_INTERNALS__,base=api.invoke;
  const mine='a'.repeat(64),phone='b'.repeat(64),pad='d'.repeat(64),group='e'.repeat(64);
  const mb=1048576,id='same-logical-transfer',name='海边旅行 · 原图.zip',now=Date.now();
  const sentAt=now-3000;
  let rows=[],outbox=[],offers=[],revision=0;
  const notify=()=>window.__qaEmit('lanpeer://transfer-changed',++revision);
  window.change=(list,multi=false)=>{
    const transfers=list.map(([status,bytes=0,confirmed=null,live=true,resuming=false,error=''],i)=>
      ({peerId:i?pad:phone,status,bytes:bytes*mb,confirmed:confirmed===null?null:confirmed*mb,
        live,resuming,error}));
    const fn=multi?group:phone;
    const first=transfers[0],done=first.status==='received';
    const total=first.status==='packing'?0:480*mb;
    const path=incoming?!done?null:'/test/received.zip':first.status==='packing'?null:'/test/sender.zip';
    const file={rowId:2,conversation:fn,message:{id,sender:incoming?phone:mine,groupId:multi?group:'',
      sentAt,text:'',filename:name,fileSize:total,fileHash:'',folderArchive:true},localFile:path,owned:!!path,
      outgoing:!incoming,delivered:transfers.filter(t=>t.status==='sent').length,recipients:transfers.length,transfers};
    const previous={rowId:1,conversation:fn,message:{id:'context',sender:incoming?mine:phone,
      groupId:multi?group:'',sentAt:now-80000,text:'照片整理好啦，记得发我一份。',filename:'',
      fileSize:0,fileHash:'',folderArchive:false},localFile:null,owned:false,outgoing:incoming,
      delivered:incoming?1:0,recipients:1};
    rows=[previous,file];
    offers=incoming&& !['received','rejected'].includes(first.status)?[{
      id,sender:phone,name,size:total,received:first.bytes,
      status:['waiting','paused','cancelled'].includes(first.status)&&!first.bytes?'pending':
        ['preparing','packing','failed'].includes(first.status)?'preview':'approved',
      transfer:first}]:[];
    outbox=incoming?[]:transfers.filter(t=>!['sent','reissued'].includes(t.status)).map(t=>({
      messageId:id,peerId:t.peerId,name,total,sent:t.bytes,error:t.error,transfer:t,
      status:({waiting:'queued',approved:'queued',interrupted:'queued',confirming:'sending',
          verifying:'sending',failed:'preview',preparing:'preview',packing:'preview'})[t.status]||t.status}));
    notify();
  };
  window.decisions=[];
  window.fireBurst=()=>{for(let i=0;i<80;i++)notify()};
  window.messageRows=()=>rows;
  api.invoke=async(cmd,args={})=>{
    const res=await base(cmd,args);
    if(cmd==='snapshot'){
      const snap=structuredClone(res);
      snap.outbox=outbox;snap.offers=offers;snap.transferRevision=revision;
      snap.settings.name=incoming?'我的手机':'书房电脑';
      const contact=incoming?'书房电脑':'我的手机';
      snap.peers[0].name=contact;snap.conversations[0].title=contact;
      const current=snap.conversations.find(x=>x.id===rows[1].conversation);
      current.last='[文件] '+name;current.updated=sentAt;
      snap.conversations.sort((a,b)=>b.updated-a.updated);
      return structuredClone(snap);
    }
    if(cmd==='history'){
      return structuredClone(rows.filter(r=>r.conversation===args.conversation&&
        (!args.before||r.rowId<args.before)).slice(-args.limit));
    }
    if(cmd==='decide_offer'||cmd==='transfer_control')decisions.push([cmd,args]);
    return res;
  };
  window.change([['packing']]);
}"""


def bubble(p):
    return p.locator('[data-message-id="same-logical-transfer"]')


def change(p, status, *rest):
    p.evaluate('phase=>change([phase])', [status, *rest])
    expect(bubble(p).locator('.flow-detail')).to_have_attribute('data-status', status)
    expect(bubble(p)).to_have_count(1)


def navigate(p, label):
    button(p.get_by_role('navigation', name='主导航'), label).click()


def fit(p):
    assert p.evaluate("""()=>{
      const width=document.documentElement.clientWidth;
      return [...document.querySelectorAll('.flow-detail, .flow-actions button, .live-transfer, .flow-group')]
        .every(e=>e.getBoundingClientRect().right<=width+1&&e.getBoundingClientRect().left>=-1&&
          e.scrollWidth<=e.clientWidth+2)
    }""")


def start(p, incoming=False):
    p.evaluate(FIXTURE, incoming)
    p.wait_for_function("Object.values(__qaEvents).some(e=>e.event==='lanpeer://transfer-changed')")
    chat(p, PHONE).click()
    expect(bubble(p)).to_contain_text('正在打包文件夹')
    expect(button(bubble(p), '打开本地文件')).to_be_disabled()
    expect(button(bubble(p), '另存为')).to_be_disabled()
    expect(bubble(p).get_by_role('progressbar')).to_have_count(0)


def sender(p):
    start(p)
    shot(p,'live-packing')
    change(p,'waiting')
    expect(bubble(p)).to_contain_text('等待对方接收')
    change(p,'sending',120,96)
    bar=bubble(p).get_by_role('progressbar')
    expect(bar).to_have_attribute('aria-valuenow','20')
    expect(bubble(p)).to_contain_text('对方已写入 96.0 MB')
    expect(bubble(p)).to_contain_text('本机已发出 120.0 MB')
    p.wait_for_timeout(530)
    change(p,'sending',192,168)
    expect(bar).to_have_attribute('aria-valuenow','35')
    expect(bubble(p)).to_contain_text('约剩')
    fit(p)
    shot(p,'live-sender')
    button(bubble(p),'暂停发送').click()
    assert p.evaluate("decisions[0][1].action")=='pause'
    change(p,'paused',192,168)
    expect(bubble(p)).not_to_contain_text('约剩')
    navigate(p,'传输')
    expect(p.locator('.transfer-card')).to_contain_text('已暂停')
    button(p,'继续发送').click()
    assert p.evaluate("decisions[1][1].action")=='resume'
    p.evaluate("change([['sending',220,204,true,true]])")
    expect(p.locator('.transfer-card')).to_contain_text('正在续传')
    expect(p.get_by_role('progressbar')).to_have_attribute('aria-valuenow','43')
    shot(p,'live-center')
    navigate(p,'聊天')
    chat(p,LAPTOP).click()
    expect(bubble(p)).to_have_count(0)
    chat(p,PHONE).click()
    expect(bubble(p)).to_contain_text('正在续传')
    change(p,'interrupted',220,204)
    expect(bubble(p)).to_contain_text('传输中断')
    change(p,'confirming',480,480)
    expect(bubble(p)).to_contain_text('等待对方确认完成')
    expect(bubble(p)).not_to_contain_text('已送达')
    change(p,'sent',480,480)
    expect(bubble(p)).to_contain_text('已送达')
    expect(button(bubble(p),'打开本地文件')).to_be_enabled()
    shot(p,'live-sender-done')


def receiver(p):
    start(p, True)
    change(p,'waiting')
    fit(p)
    shot(p,'live-invitation')
    button(bubble(p),'接收').click()
    assert p.evaluate('decisions')==[['decide_offer',{'id':'same-logical-transfer','approve':True}]]
    change(p,'approved')
    change(p,'receiving',96)
    expect(button(bubble(p),'打开本地文件')).to_be_disabled()
    p.wait_for_timeout(540)
    change(p,'receiving',168)
    expect(bubble(p).get_by_role('progressbar')).to_have_attribute('aria-valuenow','35')
    expect(bubble(p)).to_contain_text('约剩')
    fit(p)
    shot(p,'live-receiver')
    change(p,'paused',168)
    expect(bubble(p)).to_contain_text('对方已暂停')
    change(p,'receiving',216,None,True,True)
    change(p,'verifying',480)
    expect(button(bubble(p),'另存为')).to_be_disabled()
    expect(bubble(p)).to_contain_text('正在校验文件')
    shot(p,'live-verifying')
    button(p,'多选消息').click()
    bubble(p).locator('..').locator('..').click()
    bar=p.get_by_role('region',name='所选消息操作')
    expect(button(bar,'转发')).to_be_disabled()
    expect(button(bar,'保存附件')).to_be_disabled()
    button(bar,'取消多选').click()
    change(p,'received',480)
    expect(bubble(p)).to_contain_text('已接收并校验')
    expect(button(bubble(p),'打开本地文件')).to_be_enabled()
    shot(p,'live-receiver-done')
    assert not p.evaluate("__qaCalls.some(([cmd])=>['open_attachment','save_attachment','forward_attachment'].includes(cmd))")


def group_progress(p):
    p.evaluate(FIXTURE,False)
    p.evaluate("change([['sent',480,480],['sending',192,168]],true)")
    chat(p,GROUP).click()
    card=bubble(p)
    summary=card.locator('.flow-group')
    expect(summary).to_contain_text('1/2 台已送达')
    expect(summary).not_to_contain_text('2/2 台已送达')
    summary.click()
    expect(card.locator('.flow-detail')).to_have_count(2)
    expect(card).to_contain_text('我的手机')
    expect(card).to_contain_text('平板')
    fit(p)
    # Keep the narrow-screen assertion above. A taller viewport lets the
    # screenshot include the sender name on the preceding group message.
    mobile=p.viewport_size['width']<700
    p.set_viewport_size({'width':p.viewport_size['width'],'height':784 if mobile else 904})
    p.wait_for_timeout(400)
    fit(p)
    shot(p,'live-group-'+('phone' if mobile else 'desktop'))
    p.evaluate("change([['sent',480,480],['rejected',192,168]],true)")
    expect(card).to_contain_text('对方拒绝')
    button(card,'重新发送').click()
    dialog=p.get_by_role('dialog')
    expect(dialog).to_contain_text('平板')
    button(dialog,'取消').click()
    p.evaluate("change([['sent',480,480],['sent',480,480]],true)")
    expect(summary).to_contain_text('2/2 台已送达')


def cancelled_invitation(p):
    start(p, True)
    for phase in ('packing','preparing','failed','waiting','paused','cancelled'):
        change(p,phase)
        for label in ('接收','拒绝'):
            expect(button(bubble(p),label)).to_have_count(1 if phase=='waiting' else 0)
    button(p,'返回会话').click()
    navigate(p,'传输')
    expect(p.locator('.transfer-card')).to_contain_text('对方已取消')
    expect(button(p,'接收')).to_have_count(0)
    expect(button(p,'拒绝')).to_have_count(0)
    assert p.evaluate('decisions')==[]


def legacy_and_cancel(p):
    start(p)
    change(p,'sending',300,None,False)
    card=bubble(p)
    expect(card).to_contain_text('不支持实时回执')
    expect(card).not_to_contain_text('对方已写入')
    shot(p,'live-legacy')
    button(card,'取消发送').click()
    assert p.evaluate('decisions[0][1].action')=='cancel'
    change(p,'cancelled',300,None,False)
    expect(card).to_contain_text('已取消')
    change(p,'failed',0,None,None,False,'准备文件失败')
    expect(card).to_contain_text('准备文件失败')
    expect(button(card,'暂停发送')).to_have_count(0)
    count=p.evaluate("__qaCalls.filter(([cmd])=>cmd==='snapshot').length")
    p.evaluate('fireBurst()')
    p.wait_for_timeout(800)
    current=p.evaluate("__qaCalls.filter(([cmd])=>cmd==='snapshot').length")
    assert 1<=current-count<=3, (count,current)


if __name__=='__main__':
    with sync_playwright() as pw:
        browser=pw.chromium.launch(executable_path=os.getenv('CHROMIUM_PATH'),
            args=['--disable-background-networking','--disable-dev-shm-usage'])
        run(browser,sender)
        run(browser,receiver,mobile=True)
        run(browser,group_progress)
        run(browser,group_progress,mobile=True)
        run(browser,legacy_and_cancel)
        run(browser,cancelled_invitation,mobile=True)
        browser.close()
