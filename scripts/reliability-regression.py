"""Exercise production UI with deterministic Tauri IPC and synthetic data.

Run after building app/dist. Environment and dependencies match chat-actions-regression.py.
"""
import os
import runpy
import sys
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

qa = runpy.run_path(str(Path(__file__).with_name("chat-actions-regression.py")))
button, chat, row, actions, run, shot = [qa[k] for k in ("button","chat","row","actions","run","shot")]
PHONE, LAPTOP = qa["PHONE"], qa["LAPTOP"]
FILES = ["C:/资料/大目录", "C:/资料/B.txt", "C:/资料/C.png"]


def navigate(p, label):
    button(p.get_by_role("navigation", name="主导航"), label).click()


def paste(p):
    chat(p, PHONE).click()
    p.evaluate("paths=>window.__qaClipboard={kind:'files',paths}", FILES)
    p.get_by_role("textbox", name="输入消息").press("Control+v")
    expect(p.locator(".pending-item")).to_have_count(3)
    button(p, "确认发送附件").click()


def confirmed_batch(p):
    p.evaluate("window.blockFirst=true")
    paste(p)
    p.wait_for_function("!!window.releaseFirst")
    chat(p, LAPTOP).click()
    navigate(p, "传输")
    actions(p, 1)
    p.evaluate("window.releaseFirst()")
    p.wait_for_timeout(400)
    assert [(a["conversation"], a["path"]) for _,a in actions(p, 3)] == [(PHONE, f) for f in FILES]


def failed_item(p):
    p.evaluate("file=>window.__qaFailPath=file", FILES[1])
    paste(p)
    expect(p.get_by_role("alert")).to_contain_text("fixture send failure")
    expect(p.locator(".pending-item")).to_have_count(1)
    expect(p.locator(".pending-item")).to_contain_text("B.txt")
    p.evaluate("window.__qaFailPath=null")
    button(p, "确认发送附件").click()
    expect(p.locator(".pending-item")).to_have_count(0)
    assert [a["path"] for _,a in actions(p,4)] == FILES + [FILES[1]]


def cancel_multi(p, escape=False, back=False):
    p.evaluate("""files=>{
      window.blockFirst=true;
      const api=window.__TAURI_INTERNALS__, invoke=api.invoke;
      api.invoke=(cmd,args)=>cmd==='plugin:dialog|open'?Promise.resolve(files):invoke(cmd,args);
    }""", FILES[:2])
    chat(p, PHONE).click()
    if back:
        button(p, "添加附件").tap()
        button(p, "多设备").tap()
    else:
        button(p, "发送至多个设备").click()
    dialog=p.get_by_role("dialog")
    button(dialog,"选择文件").click()
    for i in (1,2):
        dialog.get_by_role("checkbox").nth(i).check()
    button(dialog,"加入发送队列").click()
    p.wait_for_function("!!window.releaseFirst")
    if back:
        p.evaluate("history.back()")
    elif escape:
        p.keyboard.press("Escape")
    else:
        dialog.locator(".dialog-footer button").first.click()
    expect(dialog).to_be_hidden()
    p.evaluate("window.releaseFirst()")
    p.wait_for_timeout(350)
    assert actions(p,1)[0][1]["conversation"] == PHONE
    expect(p.get_by_role("alert")).to_contain_text("1/4")


def escape_multi(p):
    cancel_multi(p, True)


def mobile_cancel(p):
    cancel_multi(p, back=True)
    expect(p.get_by_role("textbox",name="输入消息")).to_be_visible()


def return_failure(p):
    p.evaluate("file=>{window.__qaFailPath=file;window.blockFirst=true}", FILES[1])
    paste(p)
    p.wait_for_function("!!window.releaseFirst")
    navigate(p,"传输")
    p.evaluate("window.releaseFirst()")
    expect(p.get_by_role("alert")).to_contain_text("fixture send failure")
    navigate(p,"聊天")
    expect(p.locator(".pending-item")).to_have_count(1)
    expect(p.locator(".pending-item")).to_contain_text("B.txt")
    p.evaluate("window.__qaFailPath=null")
    button(p,"确认发送附件").click()
    assert [a["path"] for _,a in actions(p,4)] == FILES + [FILES[1]]


def mobile_preview(p):
    p.evaluate("""()=>{
      const api=window.__TAURI_INTERNALS__, invoke=api.invoke;
      api.invoke=async (cmd,args)=>{
        if(cmd==='plugin:dialog|open')return ['content://demo/1','content://demo/2','content://demo/3'];
        if(cmd==='document_names')return ['会议记录.pdf','海边照片.jpg',''];
        return invoke(cmd,args);
      };
    }""")
    chat(p, PHONE).tap()
    button(p,"添加附件").tap()
    button(p,"文件 / 图片").tap()
    items=p.locator(".pending-item")
    expect(items).to_have_count(3)
    for i,title in enumerate(["会议记录.pdf","海边照片.jpg","Android 文档 3"]):
        expect(items.nth(i)).to_contain_text(title)
    shot(p,"mobile-documents")
    button(p,"移除附件 海边照片.jpg").tap()
    button(p,"确认发送附件").tap()
    assert [a["path"] for _,a in actions(p,2)] == ["content://demo/1","content://demo/3"]


def history_boundary(p, count=201):
    p.evaluate("""() => {
      const api=window.__TAURI_INTERNALS__, base=api.invoke;
      window.count=200;
      api.invoke=async (cmd, args={})=>{
        if(cmd!=='history')return base(cmd,args);
        const sample=(await base(cmd,args))[0];
        const last=Math.min(window.count,(args.before??1e9)-1);
        const first=Math.max(1,last-args.limit+1);
        return Array.from({length:last-first+1},(_,i)=>{
          const n=first+i;
          return {...sample,rowId:n,message:{...sample.message,id:'msg'+n,text:'记录 '+n}};
        });
      }
    }""")
    chat(p, PHONE).click()
    expect(row(p,200)).to_be_visible()
    scroll=p.locator(".message-scroll")
    scroll.evaluate("el=>el.scrollTop=0")
    p.locator(".load-more").click()
    expect(row(p,1)).to_be_visible()
    p.evaluate("n=>window.count=n", count)
    scroll.evaluate("el=>el.scrollTop=el.scrollHeight")
    expect(row(p,count)).to_be_visible()
    button(p,"多选消息").click()
    p.keyboard.press("Control+a")
    button(p.locator(".selection-bar"),"复制").click()
    p.wait_for_function("!!window.copied")
    ids=[int(s.split()[1]) for s in p.evaluate("window.copied").splitlines()]
    assert ids==list(range(1,count+1)), (len(ids), sorted(set(range(1,count+1))-set(ids))[:8])


def history_burst(p):
    history_boundary(p, 425)


def hidden_pair_result(p):
    navigate(p,"设备")
    button(p,"连接设备").click()
    button(p,"连接 新设备").click()
    button(p,"数字一致，确认").click()
    button(p,"暂时关闭").click()
    expect(p.get_by_role("dialog")).to_be_hidden()
    p.evaluate("window.__qaPairFinish(__qaCalls.filter(x=>x[0]==='decide_pairing').at(-1)[1].sessionId,'rejected')")
    expect(p.get_by_role("alert")).to_contain_text("拒绝",timeout=2500)
    expect(p.get_by_role("dialog")).to_be_hidden()


def progress(p):
    navigate(p,"传输")
    bars=p.get_by_role("progressbar")
    expect(bars).to_have_count(3)
    shot(p,"progress-"+p.evaluate("document.documentElement.dataset.interfaceStyle"))
    for i,percent in enumerate((0,20,67)):
        bar=bars.nth(i)
        expect(bar).to_have_attribute("aria-valuenow",str(percent))
        rect=bar.locator("clipPath rect")
        assert rect.count()==1, "track must have a single continuous clip"
        assert abs(float(rect.get_attribute("width"))-(3+194*percent/100))<1


def draft_during_send(p):
    chat(p,PHONE).click()
    p.evaluate("""()=>{
      const api=window.__TAURI_INTERNALS__, invoke=api.invoke;
      api.invoke=async (cmd,args)=>{
        if(cmd==='send_text')await new Promise(done=>window.finishText=done);
        return invoke(cmd,args);
      };
    }""")
    field=p.get_by_role("textbox", name="输入消息")
    field.fill("先发出去")
    field.press("Enter")
    p.wait_for_function("!!window.finishText")
    field.fill("正在写的下一条")
    p.evaluate("window.finishText()")
    assert actions(p,1)==[["send_text",{"conversation":PHONE,"text":"先发出去"}]]
    expect(button(p,"发送消息")).to_be_enabled()
    expect(field).to_have_value("正在写的下一条")


def rounded_progress(p):
    navigate(p,"设置")
    button(p,"标准圆角").click()
    progress(p)
    assert p.locator(".traced-progress .progress-ink").last.get_attribute("d")=="M3 7 H197"
    shot(p,"progress-rounded")


def motion_recovery(p):
    # Exercise the sampling policy using a virtual clock. This is not an FPS test.
    p.emulate_media(reduced_motion="no-preference")
    p.add_init_script("""Object.defineProperty(navigator,'hardwareConcurrency',{value:8});
                          Object.defineProperty(navigator,'deviceMemory',{value:8});""")
    p.clock.install(time=1800000000)
    p.reload()
    expect(chat(p,PHONE)).to_be_visible()
    p.clock.pause_at(1800000060)
    mode=lambda:p.evaluate("document.documentElement.dataset.motion")
    select=lambda target:chat(p,target).evaluate("el=>el.click()")
    assert mode()=="full"
    select(PHONE)
    p.clock.run_for(32)
    p.clock.fast_forward(115)
    p.clock.fast_forward(115)
    p.clock.run_for(50)
    assert mode()=="limited", mode()
    p.clock.fast_forward(11000)
    select(LAPTOP)
    p.clock.run_for(500)
    assert mode()=="limited"
    select(PHONE)
    p.clock.run_for(500)
    assert mode()=="full", mode()
    p.get_by_role("navigation", name="主导航").get_by_role("button", name="设置", exact=True).evaluate("el=>el.click()")
    p.clock.run_for(500)
    button(p,"无动画").evaluate("el=>el.click()")
    p.clock.run_for(100)
    assert mode()=="limited"
    for label in ("设备","聊天","传输"):
        button(p.get_by_role("navigation",name="主导航"),label).evaluate("el=>el.click()")
        p.clock.run_for(500)
        assert mode()=="limited"


def duplicate_devices(p):
    p.evaluate("""()=>{
      const api=window.__TAURI_INTERNALS__,invoke=api.invoke;
      api.invoke=async (cmd,args)=>{
        const r=await invoke(cmd,args);
        if(cmd==='snapshot'){
          r.peers[0].name=r.peers[1].name='书房';
          r.conversations[0].title=r.conversations[2].title='书房';
          r.peers[2].trusted=false;
        }
        return r;
      };
    }""")
    expect(chat(p, PHONE)).to_contain_text("书房 · BBBB")
    expect(chat(p, LAPTOP)).to_contain_text("书房 · CCCC")
    chat(p,PHONE).click()
    expect(p.locator(".chat-heading")).to_contain_text("书房 · BBBB")
    button(p,"发送至多个设备").click()
    dialog=p.get_by_role("dialog")
    for suffix in ("BBBB","CCCC"):
        expect(dialog).to_contain_text("书房 · "+suffix)
    button(dialog,"取消").click()
    navigate(p,"传输")
    expect(p.locator(".transfer-card").last).to_contain_text("书房 · BBBB")
    navigate(p,"设备")
    expect(p.get_by_role("heading",name="可信设备 2")).to_be_visible()
    expect(p.get_by_role("heading",name="已撤销信任 1")).to_be_visible()


def discard(p):
    p.evaluate("""()=>{
      const api=window.__TAURI_INTERNALS__,invoke=api.invoke;
      api.invoke=async (cmd,args)=>{
        if(cmd==='decide_offer'){window.actions.push([cmd,args]);return null}
        const r=await invoke(cmd,args);
        if(cmd==='snapshot') r.offers[0].status='approved';
        return r;
      };
    }""")
    navigate(p,"传输")
    button(p,"放弃接收").click()
    dialog=p.get_by_role("dialog")
    expect(dialog).to_contain_text("原图合集.zip")
    button(dialog,"取消").click()
    actions(p,0)
    button(p,"放弃接收").click()
    button(dialog,"确认放弃").click()
    assert actions(p,1)==[["decide_offer",{"id":"offer","approve":False}]]


def resend(p):
    p.evaluate("""()=>{
      const api=window.__TAURI_INTERNALS__,invoke=api.invoke;
      api.invoke=async (cmd,args)=>{
        if(cmd==='resend_rejected'){window.actions.push([cmd,args]);return 'new-fixture-id'}
        const r=await invoke(cmd,args);
        if(cmd==='snapshot') Object.assign(r.outbox[1],{status:'rejected',total:0,sent:0});
        if(cmd==='history') r[5].rejected=1;
        return r;
      };
    }""")
    navigate(p,"传输")
    expect(p.get_by_text("对方拒绝",exact=True)).to_be_visible()
    button(p,"重新发送").click()
    dialog=p.get_by_role("dialog")
    expect(dialog).to_contain_text("我的手机")
    expect(dialog).to_contain_text("原图资料.zip")
    button(dialog,"取消").click()
    actions(p,0)
    navigate(p,"聊天")
    chat(p,PHONE).click()
    button(row(p,6),"重新发送").click()
    button(dialog,"确认重新发送").click()
    assert actions(p,1)==[["resend_rejected",{"id":"msg6","peer":PHONE}]]
    assert not p.evaluate("__qaCalls.some(([cmd])=>cmd==='transfer_control')")


if __name__=="__main__":
    failures=[]
    with sync_playwright() as pw:
        browser=pw.chromium.launch(executable_path=os.getenv("CHROMIUM_PATH"),
            args=["--disable-background-networking","--disable-dev-shm-usage"])
        cases=[confirmed_batch,failed_item,cancel_multi,escape_multi,history_boundary,history_burst,
               hidden_pair_result,progress,rounded_progress,draft_during_send,motion_recovery,resend,discard,duplicate_devices,return_failure,mobile_cancel,mobile_preview]
        for case in cases:
            if sys.argv[1:] and case.__name__ not in sys.argv[1:]:
                continue
            try:
                run(browser,case,mobile=case.__name__.startswith("mobile_"))
            except Exception as exc:
                failures.append(case.__name__)
                print(case.__name__, "FAILED", repr(exc)[:460])
        browser.close()
    if failures:
        raise SystemExit("Failed: "+", ".join(failures))
