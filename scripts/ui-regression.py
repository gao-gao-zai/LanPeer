"""Production-UI browser regression with a synthetic IPC fixture.
No Tauri native backend or physical device is claimed; the real core has separate tests.
Run: pip install playwright; playwright install chromium; python scripts/ui-regression.py
Set CHROMIUM_PATH to a system Chromium if available and LANPEER_UI_QA_DIR for screenshot output.
"""
import json, os, pathlib, subprocess, tempfile, time
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
OUT=pathlib.Path(os.environ.get('LANPEER_UI_QA_DIR',tempfile.mkdtemp(prefix='lanpeer-ui-qa-')))
OUT.mkdir(parents=True,exist_ok=True)
PORT=18743
SERVER=subprocess.Popen(['python','-m','http.server',str(PORT),'--bind','127.0.0.1','--directory',str(ROOT/'app/dist')],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
BASE=f'http://127.0.0.1:{PORT}/'
FIXTURE=r"""(() => {
 const now=Date.now(), mine='a'.repeat(64), phone='b'.repeat(64), laptop='c'.repeat(64), pad='d'.repeat(64), group='e'.repeat(64);
 const peers=[{id:phone,name:'我的手机',address:'192.168.1.24:45455',trusted:true},{id:laptop,name:'工作电脑',address:'192.168.1.33:45455',trusted:true},{id:pad,name:'平板',address:'192.168.1.25:45455',trusted:true}];
 const conversations=[{id:phone,title:'我的手机',group:false,last:'发你看看，原文件在这里。',updated:now-40000},{id:group,title:'家庭设备',group:true,last:'周末的照片已经整理好了',updated:now-230000},{id:laptop,title:'工作电脑',group:false,last:'项目资料.zip',updated:now-4000000},{id:pad,title:'平板',group:false,last:'可以开始传文件啦',updated:now-86400000}];
 const msg=(i,sender,text,filename='',size=0,folder=false,offset=0)=>({rowId:i,conversation:phone,message:{id:'msg'+i,sender,groupId:'',sentAt:now-1000000+offset,text,filename,fileSize:size,fileHash:'',folderArchive:folder},localFile:filename?'/test/'+filename:null,owned:false,outgoing:sender===mine,delivered:sender===mine&&i!==7&&i!==6?1:0,recipients:1});
 let rows=[msg(1,phone,'在电脑上收到消息了吗？','','',false,0),msg(2,mine,'收到了！现在连接很稳定。','','',false,80000),msg(3,mine,'文件直接发原图就好。','','',false,100000),msg(4,phone,'会议记录.pdf','会议记录.pdf',1843200,false,230000),msg(5,phone,'发你看看，原文件在这里。','','',false,240000),msg(6,mine,'','原图资料.zip',452*1024*1024,false,470000),msg(7,mine,'等会儿再把素材同步过去。','','',false,500000)];
 const snap={id:mine,port:45455,settings:{name:'我的电脑',autoReceive:true,maxReceiveBytes:8589934592},peers,groups:[{id:group,title:'家庭设备',owner:mine,members:[mine,phone,pad]}],conversations,offers:[{id:'offer',sender:phone,name:'原图合集.zip',size:32000000,received:0,status:'pending'}],outbox:[{messageId:'tx',peerId:laptop,status:'sending',sent:2400000,error:'',name:'项目资料.zip',total:12000000},{messageId:'msg6',peerId:phone,status:'sending',sent:Math.round(452*1024*1024*.67),error:'',name:'原图资料.zip',total:452*1024*1024}]};
 window.__qaCalls=[];window.__qaClipboard={kind:"none"};window.__qaClipboardFailure=false;window.__qaFailPath=null;window.__qaEvents={};window.__qaCallbacks={};let nextCallback=100;window.__qaEmit=(event,payload)=>{for(const info of Object.values(window.__qaEvents))if(info.event===event)window.__qaCallbacks[info.handler]?.({event,payload,id:info.handler})};window.isTauri=true;window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
 window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main',windowLabel:'main'}},transformCallback:cb=>{const id=nextCallback++;window.__qaCallbacks[id]=cb;return id},unregisterCallback:id=>{delete window.__qaCallbacks[id]},invoke:async(cmd,args={})=>{window.__qaCalls.push([cmd,args]);switch(cmd){
 case 'snapshot':return snap;
 case 'discoveries':return [[{id:phone,name:'我的手机',address:'192.168.1.24',port:45455},{id:'f'.repeat(64),name:'新设备',address:'192.168.1.50',port:45455}],null];
 case 'history':return (args.conversation===phone?rows:args.conversation===group?rows.slice(0,3):[]).filter(x=>!args.query||x.message.text.includes(args.query)||x.message.filename.includes(args.query));
 case 'send_text':rows.push(msg(rows.length+1,mine,args.text,'',0,false,600000));return rows.at(-1).message.id;
 case 'delete_message':rows=rows.filter(x=>x.message.id!==args.id);return null;
 case 'pairing_code':return 'LP1.QA_FIXTURE_ONLY_abcdefghijklmnopqrstuvwxyz0123456789';
 case 'local_addresses':return ['192.168.1.20'];
 case 'pairing_preview':return {name:'新设备',address:'192.168.1.50',id:'f'.repeat(64)};
 case 'confirm_pair':return {id:phone};
 case 'create_group':return group;
 case 'save_settings':snap.settings=args.settings;return null;
 case 'plugin:dialog|open':return '/test/selected.pdf';
 case 'send_file':if(args.path===window.__qaFailPath)throw Error('fixture send failure');return 'file-sent';
 case 'send_pasted':return 'pasted';
 case 'read_windows_clipboard':if(window.__qaClipboardFailure)throw Error('fixture clipboard busy');return window.__qaClipboard;
 case 'drag_attachment':return 'copied';
 case 'copy_attachment_file':case 'reveal_attachment':return null;
 case 'transfer_control':return null;
 case 'plugin:event|listen':window.__qaEvents[args.handler]=args;return args.handler;
 case 'plugin:event|unlisten':delete window.__qaEvents[args.eventId];return null;
 default:return null;}}};
})();"""
def test_layout(page, width, height, mobile):
    prefix='mobile' if mobile else 'desktop'
    errors=[]
    page.on('pageerror',lambda exc: errors.append(str(exc)))
    page.add_init_script(FIXTURE)
    page.goto(BASE)
    page.get_by_role('button',name='我的手机',exact=False).first.wait_for()
    page.screenshot(path=str(OUT/f'{prefix}-list.png'),animations='disabled')
    # Built-in filters and clear search.
    page.get_by_role('button',name='群聊',exact=True).click()
    assert page.get_by_role('button',name='家庭设备',exact=False).count()==1
    page.get_by_role('button',name='全部',exact=True).click()
    page.get_by_role('textbox',name='搜索会话').fill('不存在')
    page.get_by_text('未找到会话').wait_for()
    page.get_by_role('button',name='清除搜索').click()
    chat=page.get_by_role('button',name='我的手机',exact=False).first
    if mobile: chat.tap()
    else: chat.click()
    page.get_by_text('原图资料.zip',exact=True).first.wait_for()
    page.get_by_role('progressbar').first.wait_for()
    assert page.get_by_role('progressbar').first.get_attribute('aria-valuenow')=='67'
    assert page.locator('.bubble>.ink-outline').evaluate_all("nodes=>nodes.every(n=>getComputedStyle(n).position==='absolute'&&n.parentElement.scrollHeight<600)")
    page.get_by_role('button',name='暂停发送').click()
    page.wait_for_function("window.__qaCalls.some(x=>x[0]==='transfer_control'&&x[1].action==='pause'&&x[1].id==='msg6')")
    page.wait_for_timeout(450)
    page.screenshot(path=str(OUT/f'{prefix}-chat.png'),animations='disabled')
    assert page.locator('.composer').bounding_box()['y']+page.locator('.composer').bounding_box()['height']<=height+2
    assert page.locator('.chat-header').bounding_box()['y']>=-1
    if mobile:assert abs(page.locator('.composer').bounding_box()['y']+page.locator('.composer').bounding_box()['height']-height)<5
    page.get_by_role('button',name='添加附件').click()
    page.get_by_role('button',name='文件 / 图片').wait_for()
    page.wait_for_timeout(350)
    page.screenshot(path=str(OUT/f'{prefix}-attachments.png'),animations='disabled')
    # Native picker request and send_file payload stay wired, through the fixture.
    file_button=page.get_by_role('button',name='文件 / 图片')
    if mobile: file_button.tap()
    else: file_button.click()
    page.get_by_role('region',name='待发送附件').wait_for()
    assert not page.evaluate("window.__qaCalls.some(x=>x[0]==='send_file'&&x[1].path==='/test/selected.pdf')")
    page.get_by_role('button',name='确认发送附件').click()
    page.wait_for_function("window.__qaCalls.some(x=>x[0]==='send_file'&&x[1].path==='/test/selected.pdf')")
    page.get_by_role('region',name='待发送附件').wait_for(state='hidden')
    if not mobile:
        box=page.get_by_role('textbox',name='输入消息')
        box.fill('保留草稿');box.focus()
        page.evaluate("paths=>window.__qaClipboard={kind:'files',paths}", [r'C:\Pictures\照片.png',r'D:\资料\report.pdf'])
        box.press('Control+v')
        pending=page.get_by_role('region', name='待发送附件');pending.wait_for()
        pending.get_by_text('照片.png',exact=True).wait_for()
        pending.get_by_text('report.pdf',exact=True).wait_for()
        assert box.input_value()=='保留草稿'
        assert not page.evaluate("window.__qaCalls.some(x=>x[0]==='send_file'&&x[1].path.includes('照片.png'))")
        page.get_by_role('button',name='移除附件 report.pdf').click()
        page.get_by_role('button',name='全部移除').click()
        pending.wait_for(state='hidden')
        page.evaluate("window.__qaClipboard={kind:'text',text:'纯文本'}")
        box.fill('');box.press('Control+v');assert box.input_value()=='纯文本' or page.wait_for_function("document.querySelector('textarea').value==='纯文本'")
        box.fill('')
        page.evaluate("window.__qaClipboard={kind:'image',name:'clipboard.png',bytes:Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aP1sAAAAASUVORK5CYII='),c=>c.charCodeAt(0))}")
        box.press('Control+v');pending.wait_for()
        pending.get_by_role('img',name='图片预览').wait_for()
        assert not page.evaluate("window.__qaCalls.some(x=>x[0]==='send_pasted')")
        page.get_by_role('button',name='确认发送附件').click()
        page.wait_for_function("window.__qaCalls.some(x=>x[0]==='send_pasted'&&x[1].name==='clipboard.png')")
        pending.wait_for(state='hidden')
        # Tauri's physical coordinates are interpreted only inside the active chat.
        page.wait_for_function("Object.values(window.__qaEvents).some(x=>x.event==='tauri://drag-drop')")
        page.evaluate("window.__qaEmit('tauri://drag-drop',{paths:['C:/sidebar.txt'],position:{x:40,y:100}})")
        assert pending.count()==0
        page.evaluate("window.__qaEmit('tauri://drag-drop',{paths:['C:/drop.txt'],position:{x:700,y:420}})")
        pending.get_by_text('drop.txt',exact=True).wait_for()
        assert not page.evaluate("window.__qaCalls.some(x=>x[0]==='send_file'&&x[1].path==='C:/drop.txt')")
        page.evaluate("window.__qaFailPath='C:/drop.txt'")
        page.get_by_role('button',name='确认发送附件').click()
        page.get_by_text('fixture send failure',exact=False).wait_for()
        pending.get_by_text('drop.txt',exact=True).wait_for()
        page.evaluate("window.__qaFailPath=null")
        page.get_by_role('button',name='确认发送附件').click()
        pending.wait_for(state='hidden')
        # Native outgoing file drag receives an existing message ID, never path.
        filecard=page.locator('.file-card').filter(has_text='原图资料.zip')
        filecard.scroll_into_view_if_needed();b=filecard.bounding_box()
        page.mouse.move(b['x']+10,b['y']+10);page.mouse.down();page.mouse.move(b['x']+25,b['y']+15,steps=3);page.mouse.up()
        page.wait_for_function("window.__qaCalls.some(x=>x[0]==='drag_attachment'&&x[1].id==='msg6'&&!x[1].path)")
    # Rapid tray toggles must settle to exactly one composer, no stale chat.
    toggle=page.locator('.attach-toggle')
    toggle.click();toggle.click();toggle.click();toggle.click()
    page.wait_for_timeout(350)
    assert page.locator('.composer').count()==1
    box=page.get_by_role('textbox',name='输入消息')
    box.fill('本机测试草稿')
    if mobile:
        box.press('Enter')
        assert '\n' in box.input_value(), 'Mobile Enter must insert newline'
        page.get_by_role('button',name='返回会话').click()
        page.get_by_role('button',name='我的手机',exact=False).first.click()
    else:
        page.get_by_role('button',name='家庭设备',exact=False).click()
        page.get_by_role('button',name='我的手机',exact=False).first.click()
    assert '本机测试草稿' in page.get_by_role('textbox',name='输入消息').input_value(), 'draft lost switching chats'
    page.get_by_role('button',name='发送消息').click()
    page.wait_for_function("window.__qaCalls.some(x=>x[0]==='send_text'&&x[1].text.includes('本机测试草稿'))")
    assert page.get_by_role('textbox',name='输入消息').input_value()==''
    page.get_by_role('button',name='搜索聊天记录').click()
    page.get_by_role('textbox',name='搜索聊天记录').fill('会议')
    page.get_by_text('会议记录.pdf',exact=True).first.wait_for()
    page.get_by_role('button',name='关闭搜索').click()
    if mobile:
        # Keyboard viewport reduction without native soft keyboard.
        page.set_viewport_size({'width':width,'height':height-310})
        page.get_by_role('textbox',name='输入消息').fill('键盘下输入')
        assert page.get_by_role('button',name='发送消息').bounding_box()['y']<height-310
        assert page.evaluate('document.documentElement.scrollWidth===innerWidth')
        page.screenshot(path=str(OUT/'mobile-compact-keyboard.png'),animations='disabled')
        page.set_viewport_size({'width':width,'height':height})
        page.get_by_role('button',name='返回会话').click()
    page.get_by_role('navigation',name='主导航').get_by_role('button',name='设备',exact=True).click()
    page.get_by_text('可信设备',exact=False).first.wait_for()
    page.screenshot(path=str(OUT/f'{prefix}-devices.png'),animations='disabled')
    page.wait_for_timeout(350)
    page.get_by_role('button',name='手动配对').click()
    page.get_by_role('dialog').wait_for()
    page.wait_for_timeout(350)
    page.screenshot(path=str(OUT/f'{prefix}-pairing.png'),animations='disabled')
    page.get_by_role('textbox',name='对方配对码').fill('LP1.QA_PEER_FIXTURE')
    page.get_by_role('textbox',name='对方局域网 IP').fill('192.168.1.50')
    page.get_by_role('button',name='检查对方身份').click()
    confirmation=page.get_by_role('button',name='确认配对')
    confirmation.wait_for()
    assert confirmation.is_disabled(), 'Must independently compare fingerprint before confirmation'
    page.get_by_role('checkbox',name='已从对方设备独立核对完整指纹').check()
    assert confirmation.is_enabled()
    page.get_by_role('button',name='关闭',exact=True).click()
    page.get_by_role('navigation',name='主导航').get_by_role('button',name='传输',exact=True).click()
    page.get_by_text('原图合集.zip',exact=True).wait_for()
    page.wait_for_timeout(350)
    page.screenshot(path=str(OUT/f'{prefix}-transfers.png'),animations='disabled')
    page.get_by_role('navigation',name='主导航').get_by_role('button',name='设置',exact=True).click()
    page.get_by_role('button',name='深色',exact=True).click()
    page.wait_for_function("document.documentElement.dataset.theme==='dark'")
    page.get_by_role('navigation',name='主导航').get_by_role('button',name='聊天',exact=True).click()
    if mobile: page.get_by_role('button',name='新建聊天',exact=True).tap()
    else: page.keyboard.press('Control+n')
    page.get_by_role('dialog',name='新建聊天').wait_for()
    page.get_by_role('button',name='新建群聊',exact=False).click()
    page.get_by_role('dialog',name='新建群聊').wait_for()
    assert page.get_by_role('button',name='创建群聊').is_disabled()
    page.get_by_role('textbox',name='群名称').fill('测试群')
    page.get_by_role('checkbox').first.check()
    page.get_by_role('button',name='创建群聊').click()
    page.wait_for_function("window.__qaCalls.some(x=>x[0]==='create_group')")
    if mobile:
        page.get_by_role('button',name='返回会话').click()
    else:
        page.keyboard.press('Control+k')
        page.wait_for_timeout(250)
        assert page.get_by_role('textbox',name='搜索会话').evaluate('(el)=>document.activeElement===el')
    page.get_by_role('button',name='我的手机',exact=False).first.click()
    page.wait_for_timeout(400)
    page.screenshot(path=str(OUT/f'{prefix}-dark.png'),animations='disabled')
    if not mobile:
        page.set_viewport_size({'width':380,'height':500})
        page.wait_for_timeout(350)
        assert page.get_by_role('button',name='关闭窗口').is_visible()
        assert page.get_by_role('button',name='最小化').is_visible()
        assert page.get_by_role('button',name='返回会话').is_visible()
        assert page.get_by_role('button',name='发送消息').bounding_box()['y']<500
        assert page.evaluate('document.documentElement.scrollWidth===innerWidth')
        page.screenshot(path=str(OUT/'desktop-narrow.png'),animations='disabled')
    assert not errors, errors
    print(prefix,'passed', len(page.evaluate('window.__qaCalls')), 'IPC fixture calls')
try:
 time.sleep(.8)
 with sync_playwright() as pw:
    launch={'headless':True,'args':['--no-sandbox','--disable-dev-shm-usage']}
    if os.getenv('CHROMIUM_PATH'):launch['executable_path']=os.environ['CHROMIUM_PATH']
    browser=pw.chromium.launch(**launch)
    for width,height,mobile in ((1152,780,False),(390,844,True)):
        ctx=browser.new_context(record_video_dir=str(OUT/'videos'),record_video_size={'width':width,'height':height},viewport={'width':width,'height':height},is_mobile=mobile,has_touch=mobile,user_agent='Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/130.0 Mobile Safari/537.36' if mobile else 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130.0 Safari/537.36')
        test_layout(ctx.new_page(),width,height,mobile)
        ctx.close()
    page=browser.new_page(viewport={'width':360,'height':640},has_touch=True,reduced_motion='reduce')
    page.goto(BASE)
    page.get_by_text('开始第一段对话').wait_for()
    page.screenshot(path=str(OUT/'mobile-empty.png'),animations='disabled')
    page.get_by_role('button',name='新建聊天',exact=True).click()
    page.get_by_role('dialog').wait_for()
    assert page.evaluate("matchMedia('(prefers-reduced-motion: reduce)').matches")
    assert page.evaluate("document.documentElement.scrollWidth===innerWidth")
    page.screenshot(path=str(OUT/'mobile-empty-new.png'),animations='disabled')
    browser.close()
 print('Screenshots:',OUT)
finally:
 SERVER.terminate();SERVER.wait()
