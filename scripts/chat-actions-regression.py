"""Exercise the production bundle against fake Tauri commands only.

Build app/dist, install Python Playwright and Chromium, then run:
    python scripts/chat-actions-regression.py
CHROMIUM_PATH selects the browser. LANPEER_UI_QA_DIR enables screenshots.
No LAN peers, file pickers, Explorer windows or real messages are used.
"""
import base64
import os
import re
from pathlib import Path
from urllib.parse import urlsplit

from playwright.sync_api import expect, sync_playwright


ROOT = Path(__file__).resolve().parents[1]
DIST = (ROOT / "app/dist").resolve()
OUT = os.getenv("LANPEER_UI_QA_DIR")
BASE = "http://127.0.0.1/"
PHONE, LAPTOP, PAD, GROUP = (char * 64 for char in "bcde")
EVENT = "lanpeer://native-drop"
HOVER = re.compile(r"\bdrop-target\b")
FIXTURE = (ROOT / "scripts/ui-regression.py").read_text(encoding="utf-8").split(
    'FIXTURE=r"""', 1
)[1].split('"""', 1)[0]

# The shared fixture knows the original commands. Keep new invocations separate
# from the snapshot/history polling noise. Cross-chat sends must not append to
# the fixture's single mutable phone history.
EXTRA = r"""
;(() => {
  const api = window.__TAURI_INTERNALS__, base = api.invoke;
  window.actions = [];
  Object.defineProperty(navigator, 'clipboard', {value:{writeText:async text=>{window.copied = text}}});
  window.failId = null;
  api.invoke = async (cmd, args = {}) => {
    if (['send_text','send_file','send_pasted','forward_attachment',
         'save_attachment_to_folder','save_attachment','delete_message'].includes(cmd)) {
      actions.push([cmd, args]);
      if (args.id && args.id === window.failId) throw Error('模拟操作失败');
    }
    if (cmd === 'plugin:dialog|open' && args.options?.directory) {
      await base(cmd, args);
      return 'D:/导出';
    }
    if (cmd === 'plugin:dialog|save') return 'content://fixture/copy';
    if (cmd === 'forward_attachment' || cmd === 'send_text') return 'sent-' + actions.length;
    if (cmd === 'save_attachment_to_folder') return args.id + '.bin';
    if (cmd === 'send_file' && window.blockFirst) {
      window.blockFirst = false;
      await new Promise(resolve => { window.releaseFirst = resolve });
    }
    const result = await base(cmd, args);
    if (cmd === 'snapshot' && window.revoked) {
      return {...result,
        peers:result.peers.map(p => p.id === window.revoked ? {...p, trusted:false} : p),
        conversations:result.conversations.map(c => c.id === window.revoked
          ? {...c, title:'已撤销的平板'} : c)
      };
    }
    if (cmd === 'history') return result.map(r => r.localFile ? {...r, owned:true} : r);
    return result;
  };
})();
"""


def serve(route):
    url = urlsplit(route.request.url)
    if url.netloc != "127.0.0.1":
        return route.abort()
    path = (DIST / (url.path.lstrip("/") or "index.html")).resolve()
    if not path.is_relative_to(DIST) or not path.is_file():
        return route.fulfill(status=404, body="missing")
    return route.fulfill(path=path)


def button(root, name):
    return root.get_by_role("button", name=name, exact=True)


def chat(page, target):
    return page.locator(f'.conversation-item[data-chat-id="{target}"]')


def shot(page, tag):
    if OUT:
        Path(OUT).mkdir(parents=True, exist_ok=True)
        page.screenshot(path=Path(OUT) / f"actions-{tag}.png", scale="css")


def center(locator):
    return locator.evaluate("""el => {
      const r = el.getBoundingClientRect();
      return {x:Math.round((r.x+r.width/2)*devicePixelRatio),
              y:Math.round((r.y+r.height/2)*devicePixelRatio)};
    }""")


def native(page, point, phase, **data):
    payload = dict(type=phase, position=point, **data)
    page.evaluate("([event,payload]) => window.__qaEmit(event,payload)", [EVENT, payload])


def dom_link(locator, mime, url):
    locator.evaluate("""(el, [mime,url]) => {
      const data = new DataTransfer(), r = el.getBoundingClientRect();
      data.setData(mime,url);
      for (const type of ['dragenter','dragover','drop']) {
        el.dispatchEvent(new DragEvent(type,{bubbles:true,cancelable:true,dataTransfer:data,
          clientX:r.x+r.width/2,clientY:r.y+r.height/2}));
      }
    }""", [mime, url])


def actions(page, count):
    if count:
        page.wait_for_function("n => window.actions.length >= n", arg=count)
    calls = page.evaluate("window.actions")
    assert len(calls) == count, calls
    return calls


def quick_drop(page):
    page.wait_for_function("name => Object.values(__qaEvents).some(x => x.event === name)", arg=EVENT)
    laptop, group = chat(page, LAPTOP), chat(page, GROUP)
    chat(page, PHONE).click()
    draft = page.get_by_role("textbox", name="输入消息")
    draft.fill("不要换会话，也不要改掉草稿")

    # Use real layout and DPR=2. Incorrect conversion lands on a different row.
    target = center(laptop)
    native(page, target, "enter")
    native(page, target, "over")
    expect(laptop).to_have_class(HOVER)
    shot(page, "drop-target")
    native(page, target, "leave")
    expect(laptop).not_to_have_class(HOVER)

    # A canceled drag, a non-chat target and a modal must never send.
    native(page, target, "over")
    native(page, {"x": 2, "y": 2}, "drop", paths=["C:/outside.txt"])
    expect(laptop).not_to_have_class(HOVER)
    native(page, target, "over")
    native(page, center(group), "drop", paths=["C:/changed-row.txt"])
    button(page, "会话信息").click()
    expect(page.get_by_role("dialog")).to_be_visible()
    native(page, target, "drop", paths=["C:/modal.txt"])
    page.keyboard.press("Escape")
    expect(page.get_by_role("dialog")).to_be_hidden()
    dom_link(laptop, "text/plain", "just some words")
    actions(page, 0)

    paths = ["C:/项目/会议.pdf", "C:/项目/原图", "C:/项目/照片.png"]
    native(page, target, "over")
    native(page, target, "drop", paths=paths)
    sent = actions(page, 3)
    assert [(cmd, a["conversation"], a["path"]) for cmd, a in sent] == [
        ("send_file", LAPTOP, path) for path in paths
    ]
    expect(laptop).not_to_have_class(HOVER)
    url = "https://example.invalid/page?t=42#anchor"
    native(page, center(group), "over")
    native(page, center(group), "drop", url=url)
    assert actions(page, 4)[-1] == ["send_text", {"conversation": GROUP, "text": url}]
    dom_link(laptop, "text/uri-list", "# Example\r\n" + url + "\r\n")
    dom_link(group, "text/plain", "https://example.invalid/another")
    assert actions(page, 6)[-2:] == [
        ["send_text", {"conversation": LAPTOP, "text": url}],
        ["send_text", {"conversation": GROUP, "text": "https://example.invalid/another"}],
    ]
    png = list(base64.b64decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aP1sAAAAASUVORK5CYII="
    ))
    native(page, target, "drop", image={"name": "drop.png", "bytes": png})
    assert actions(page, 7)[-1] == [
        "send_pasted", {"conversation": LAPTOP, "name": "drop.png", "bytes": png}
    ]
    expect(draft).to_have_value("不要换会话，也不要改掉草稿")
    expect(chat(page, PHONE)).to_have_attribute("aria-pressed", "true")
    expect(page.get_by_role("region", name="待发送附件")).to_have_count(0)

    # The existing chat pane still requires confirmation.
    native(page, center(page.locator(".chat-stage")), "drop", paths=["C:/preview.pdf"])
    expect(page.locator(".pending-item")).to_contain_text("preview.pdf")
    actions(page, 7)


def locked_recipient(page):
    # A revoked peer stays in history; neither it nor a group containing it is a target.
    page.evaluate("id => window.revoked=id", PAD)
    expect(chat(page, PAD)).to_contain_text("已撤销的平板")
    for blocked in (PAD, GROUP):
        item = chat(page, blocked)
        point = center(item)
        native(page, point, "over")
        expect(item).not_to_have_class(HOVER)
        native(page, point, "drop", paths=["C:/must-not-send.pdf"])
        expect(page.get_by_role("alert")).to_contain_text("互认")
    actions(page, 0)

    # A slow first command must not tie the rest of the batch to mounted views.
    chat(page, PHONE).click()
    page.evaluate("window.blockFirst=true")
    paths = ["C:/目录", "C:/文档.pdf", "C:/图.png"]
    native(page, center(chat(page, LAPTOP)), "drop", paths=paths)
    page.wait_for_function("!!window.releaseFirst")
    nav = page.get_by_role("navigation", name="主导航")
    button(nav, "传输").click()
    expect(page.get_by_role("heading", name="传输", exact=True)).to_be_visible()
    actions(page, 1)
    page.evaluate("window.releaseFirst()")
    assert actions(page, 3) == [
        ["send_file", {"conversation": LAPTOP, "path": path, "keepCopy": True}]
        for path in paths
    ]


def confirm_drop(page):
    nav = page.get_by_role("navigation", name="主导航")
    button(nav, "设置").click()
    page.get_by_role("switch", name=re.compile("拖到会话时先确认")).check()
    button(nav, "聊天").click()
    chat(page, LAPTOP).wait_for()
    page.wait_for_function("name => Object.values(__qaEvents).some(x => x.event === name)", arg=EVENT)
    dialog = page.get_by_role("dialog", name="确认快捷发送")
    native(page, center(chat(page, LAPTOP)), "drop", paths=["C:/cancel.png"])
    expect(dialog).to_contain_text("工作电脑")
    expect(dialog).to_contain_text("cancel.png")
    button(dialog, "取消").click()
    expect(dialog).to_be_hidden()
    actions(page, 0)
    page.wait_for_function("name => Object.values(__qaEvents).some(x => x.event === name)", arg=EVENT)
    native(page, center(chat(page, GROUP)), "drop", paths=["C:/ok.png"])
    expect(dialog).to_contain_text("家庭设备")
    shot(page, "confirm")
    actions(page, 0)
    button(dialog, "确认发送").click()
    assert actions(page, 1) == [
        ["send_file", {"conversation": GROUP, "path": "C:/ok.png", "keepCopy": True}]
    ]


def row(page, n):
    return page.locator(".message-row").filter(has=page.locator(f'[data-message-id="msg{n}"]'))


def selection(page):
    chat(page, PHONE).click()
    bar = page.locator(".selection-bar")
    draft = page.get_by_role("textbox", name="输入消息")
    draft.fill("保留当前会话草稿")
    row(page, 5).locator(".bubble").click(modifiers=["Control"])
    expect(row(page, 5)).to_have_attribute("aria-checked", "true")
    page.keyboard.press("Escape")
    expect(bar).to_be_hidden()

    # Select in reverse order. A PDF has both filename and text in the fixture
    # but forwarding it must enqueue exactly one attachment, in timeline order.
    button(page, "多选消息").click()
    row(page, 5).click()
    row(page, 4).press("Space")
    expect(row(page, 4)).to_have_attribute("aria-checked", "true")
    expect(row(page, 5)).to_have_attribute("aria-checked", "true")
    shot(page, "multi-select")
    button(bar, "转发").click()
    dialog = page.get_by_role("dialog", name="转发消息")
    dialog.get_by_role("radio", name=re.compile("工作电脑")).click()
    actions(page, 0)
    button(dialog, "确认转发").click()
    assert actions(page, 2) == [
        ["forward_attachment", {"id": "msg4", "conversation": LAPTOP}],
        ["send_text", {"conversation": LAPTOP, "text": "发你看看，原文件在这里。"}],
    ]
    expect(bar).to_be_hidden()
    expect(draft).to_have_value("保留当前会话草稿")

    button(page, "多选消息").click()
    page.keyboard.press("Control+a")
    expect(bar).to_contain_text("已选 7 条")
    button(bar, "清除选择").click()
    expect(bar).to_contain_text("已选 0 条")
    # Shift-click selects a range. Copying never touches the host clipboard.
    row(page, 5).click()
    row(page, 3).click(modifiers=["Shift"])
    button(bar, "复制").click()
    expect(bar).to_be_hidden()
    assert page.evaluate("window.copied") == "文件直接发原图就好。\n会议记录.pdf\n发你看看，原文件在这里。"

    # Save once per file, with one destination prompt for the batch.
    button(page, "多选消息").click()
    row(page, 4).click()
    row(page, 6).click()
    button(bar, "保存附件").click()
    assert actions(page, 4)[2:] == [
        ["save_attachment_to_folder", {"id": f"msg{n}", "directory": "D:/导出"}]
        for n in (4, 6)
    ]
    assert page.evaluate(
        "__qaCalls.filter(([cmd,a]) => cmd==='plugin:dialog|open' && a.options.directory).length"
    ) == 1
    expect(bar).to_be_hidden()

    # Cancel then retry the deletion, preserving local attachment copies by default.
    button(page, "多选消息").click()
    row(page, 4).click()
    row(page, 5).click()
    button(bar, "删除").click()
    dialog = page.get_by_role("dialog", name="删除所选消息")
    button(dialog, "取消").click()
    actions(page, 4)
    button(bar, "删除").click()
    button(dialog, "确认删除").click()
    assert actions(page, 6)[4:] == [
        ["delete_message", {"id": f"msg{n}", "deleteOwnedFile": False}]
        for n in (4, 5)
    ]
    expect(bar).to_be_hidden()
    expect(row(page, 4)).to_have_count(0)
    expect(row(page, 5)).to_have_count(0)
    expect(row(page, 6)).to_have_count(1)



def paged_selection(page):
    # Polling, recycling rows and loading another page must not change the selection.
    page.evaluate("""() => {
      const api = window.__TAURI_INTERNALS__, base = api.invoke;
      window.count = 200;
      api.invoke = async (cmd, args = {}) => {
        if (cmd !== 'history') return base(cmd, args);
        const sample = (await base(cmd, args))[0];
        const last = Math.min(window.count, (args.before ?? 1e9)-1);
        const first = Math.max(1, last - args.limit + 1);
        return Array.from({length:last-first+1}, (_, i) => {
          const n = first+i;
          return {...sample, rowId:n, message:{...sample.message, id:'msg'+n, text:'记录 '+n}};
        });
      };
    }""")
    chat(page, PHONE).click()
    expect(row(page, 200)).to_be_visible()
    button(page, "多选消息").click()
    row(page, 200).click()
    scroll = page.locator(".message-scroll")
    scroll.evaluate("el => el.scrollTop = 0")
    page.locator(".load-more").click()
    expect(row(page, 1)).to_be_visible()
    row(page, 1).click()
    page.evaluate("window.count = 201")
    scroll.evaluate("el => el.scrollTop = el.scrollHeight")
    expect(row(page, 200)).to_have_attribute("aria-checked", "true")
    button(page.locator(".selection-bar"), "复制").click()
    expect(page.locator(".selection-bar")).to_be_hidden()
    assert page.evaluate("window.copied") == "记录 1\n记录 200"
    actions(page, 0)


def partial_failure(page):
    chat(page, PHONE).click()
    bar = page.locator(".selection-bar")
    button(page, "多选消息").click()
    row(page, 4).click()
    row(page, 6).click()
    page.evaluate("window.failId='msg4'")
    button(bar, "保存附件").click()
    actions(page, 2)
    expect(row(page, 4)).to_have_attribute("aria-checked", "true")
    expect(row(page, 6)).to_have_attribute("aria-checked", "false")
    expect(page.get_by_role("alert")).to_contain_text("模拟操作失败")
    toast = page.get_by_role("alert").bounding_box()
    assert toast["y"] + toast["height"] <= bar.bounding_box()["y"], "toast hides retry actions"
    page.evaluate("window.failId=null")
    button(bar, "保存附件").click()
    expect(bar).to_be_hidden()
    assert [a["id"] for _, a in actions(page, 3)] == ["msg4", "msg6", "msg4"]


def mobile_selection(page):
    chat(page, PHONE).tap()
    button(row(page, 5), "消息操作").tap()
    button(page.get_by_role("dialog"), "多选").tap()
    bar = page.locator(".selection-bar")
    expect(row(page, 5)).to_have_attribute("aria-checked", "true")
    row(page, 4).tap()
    expect(row(page, 4)).to_have_attribute("aria-checked", "true")
    for label in ["取消多选", "转发", "保存附件", "复制", "删除"]:
        expect(button(bar, label)).to_be_in_viewport(ratio=0.99)
    shot(page, "mobile-selection")
    button(bar, "保存附件").tap()
    assert actions(page, 1) == [
        ["save_attachment", {"id": "msg4", "path": "content://fixture/copy"}]
    ]
    expect(bar).to_be_hidden()
    button(page, "多选消息").tap()
    row(page, 5).tap()
    button(bar, "取消多选").tap()
    expect(bar).to_be_hidden()
    actions(page, 1)


def run(browser, case, mobile=False):
    context = browser.new_context(
        user_agent=("Mozilla/5.0 (Linux; Android 14) Chrome/130.0 Mobile" if mobile
                    else "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/130.0"),
        viewport={"width": 360, "height": 640} if mobile else {"width": 1152, "height": 780},
        device_scale_factor=2, is_mobile=mobile, has_touch=mobile,
        service_workers="block", reduced_motion="reduce",
    )
    context.route("**/*", serve)
    page = context.new_page()
    page.set_default_timeout(12000)
    errors = []
    page.on("pageerror", lambda exc: errors.append(str(exc)))
    page.add_init_script(FIXTURE + EXTRA)
    page.goto(BASE)
    expect(chat(page, PHONE)).to_be_visible()
    try:
        case(page)
        assert not errors, errors
        print(case.__name__, "passed")
    except Exception:
        shot(page, case.__name__ + "-failure")
        if errors:
            print(errors)
        raise
    finally:
        context.close()


if __name__ == "__main__":
    if not (DIST / "index.html").exists():
        raise SystemExit("Build the production frontend first (cd app && npm run build).")
    with sync_playwright() as pw:
        browser = pw.chromium.launch(
            executable_path=os.getenv("CHROMIUM_PATH"),
            args=["--disable-background-networking", "--disable-dev-shm-usage"],
        )
        run(browser, quick_drop)
        run(browser, locked_recipient)
        run(browser, confirm_drop)
        run(browser, selection)
        run(browser, paged_selection)
        run(browser, partial_failure)
        run(browser, mobile_selection, mobile=True)
        browser.close()
