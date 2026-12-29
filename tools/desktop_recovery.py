#!/usr/bin/env python3
"""Keyboard-only GTK import and recent-project recovery in the actual desktop."""
from pathlib import Path
import argparse
import json
import tempfile
import time

from desktop_driver import Native
from desktop_ice import chains, wait_ready
from desktop_x11 import find, xdo
from pty_matrix import sha, write


def keys(*seq):
    xdo("key", "--clearmodifiers", "--delay", 75, *seq)


def focus(app, selector):
    # Navigate through the natural tab order. Never use element.focus() or
    # simulated DOM events to skip a trap or a missing keyboard focus target.
    for n in range(70):
        if app.eval("document.activeElement.matches(arguments[0])", selector):
            return n
        keys("Tab")
    raise AssertionError("tab order did not reach "+selector+" at "+str(app.eval(
        "[document.activeElement.tagName, document.activeElement.getAttribute('aria-label')]")))


def opener(app, cancel=False):
    xdo("windowfocus", "--sync", find("Sophy"))
    keys("ctrl+i")
    dialog=find("Add posterior files")
    xdo("windowfocus", "--sync", dialog)
    time.sleep(.25)
    if cancel:
        keys("Escape")
        app.wait("document.querySelector('#browse') && !document.querySelector('[role=dialog]')")
    return dialog


def review(app, root, record):
    paths=chains(root, 150)[:2]
    record["input_sha256"]=[sha(path) for path in paths]
    app.wait("document.querySelector('.empty-projects')?.textContent.includes('No recent projects')")
    opener(app,True)
    time.sleep(.3)
    assert app.rpc({"op":"recent_list"})==[]
    assert not app.eval("document.querySelector('.review-file')")
    record["cancel_then_retry"]=True
    opener(app)
    keys("ctrl+l")
    time.sleep(.2)
    xdo("type","--delay","2",str(paths[0].resolve()))
    time.sleep(.5)
    keys("Return")
    app.wait("document.querySelector('.review-file') && [...document.querySelectorAll('button')].some(b=>b.textContent==='Import files'&&!b.disabled)")
    xdo("windowfocus","--sync",find("Sophy"))
    for n in range(70):
        if app.eval("document.activeElement?.textContent==='Import files'"):
            break
        keys("Tab")
    else:
        raise AssertionError("unreachable review confirmation")
    keys("Return")
    wait_ready(app,1)
    record["review_tabs"]=n
    keys("ctrl+f")
    app.wait("document.activeElement.type==='search'")
    xdo("type","--delay","35","clockRate")
    app.wait("document.querySelectorAll('.sp-param').length===1")
    keys("Return")
    app.wait("document.querySelector('.sp-param[data-column=clockRate]')?.getAttribute('aria-pressed')==='true'")
    app.wait("document.querySelector('#traceHeading')?.dataset.column==='clockRate'")
    keys("Escape")
    wait_ready(app,1)
    record["detail_tabs"]=focus(app,"#detail")
    keys("space")
    app.wait("document.querySelector('#detail').getAttribute('aria-expanded')==='true'")
    keys("space")
    app.wait("document.querySelector('#detail').getAttribute('aria-expanded')==='false'")
    record["keyboard_import_and_detail"]=True
    # The second file can be admitted using a keyboard-accessible path dialog.
    app.click(".sp-brand[data-screen=Dashboard]")
    app.button("Enter paths")
    app.wait("document.querySelector('textarea')")
    app.type('textarea[aria-label="File paths"]',paths[1].resolve())
    app.button("Import")
    app.wait("document.querySelector('.review-file')")
    app.button("Import files")
    wait_ready(app,2)
    record["chain_tabs"]=focus(app,"#chain")
    keys("Down","Down","Down","Return")
    app.wait("document.querySelector('#chain').value==='c2'")
    wait_ready(app,1)
    assert app.eval("document.querySelector('#chain-value').textContent").startswith("Chain 2")
    # Return can open the native select popup after an arrow-key selection.
    keys("Escape")
    xdo("windowfocus","--sync",find("Sophy"))
    record["keyboard_chain"]=True
    return paths


def recover(app, root, record):
    project=root/"original.json"
    moved=root/"moved.json"
    path='[aria-label="Project path"]'
    keys("ctrl+s")
    app.wait("document.querySelector('[aria-label=\"Project path\"]')")
    app.type('[aria-label="Project name"]',"Relocation test")
    app.type(path,project.resolve())
    app.button("Save project")
    wait_ready(app,1)
    assert project.is_file()
    digest=sha(project)
    recent=lambda: app.rpc({"op":"recent_list"})
    registered=recent()
    assert len(registered)==1 and registered[0]["available"] and "path" not in registered[0]
    project.rename(moved)
    app.click(".sp-brand[data-screen=Dashboard]")
    app.wait("document.querySelector('.open-recent')?.textContent.includes('File moved')")
    app.click("[aria-label='Search projects']")
    search="[aria-label='Filter recent projects']"
    app.type(search,"empty match")
    app.wait("document.querySelector('.empty-projects')?.textContent.includes('No matching projects')")
    app.type(search,"location")
    app.wait("document.querySelector('.open-recent')")
    app.click(".open-recent")
    app.wait("document.querySelector('[role=dialog]')?.textContent.includes('Locate moved project')")
    app.type(path,moved.resolve())
    app.button("Open project")
    wait_ready(app,1)
    assert app.eval("document.querySelector('#chain').value")== 'c2'
    relocated=recent()
    assert len(relocated)==1 and relocated[0]["id"]==registered[0]["id"] and relocated[0]["available"]
    app.click(".sp-brand[data-screen=Dashboard]")
    app.wait("document.querySelector('.open-recent .sp-muted')")
    app.click(".open-recent")
    wait_ready(app,1)
    assert app.eval("document.querySelector('#chain').value")== 'c2'
    app.click(".sp-brand[data-screen=Dashboard]")
    app.wait("document.querySelector('.open-recent')")
    app.click('[aria-label="Remove Relocation test from recent projects"]')
    app.wait("document.querySelector('.empty-projects')?.textContent.includes('Save this workspace for later')")
    assert recent()==[] and sha(moved)==digest and not project.exists()
    record["relocation"]=dict(same_identity=True,search=True,restore_chain=2,forgotten=True,
                              file_intact=True,bytes=moved.stat().st_size)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--desktop",type=Path,default=Path("apps/desktop/src-tauri/target/release/sophy-desktop"))
    parser.add_argument("--out",type=Path,required=True)
    a=parser.parse_args()
    if not __debug__:parser.error("requires assertions")
    a.out.mkdir(exist_ok=False,parents=True)
    record=dict(driver_sha256=sha(Path(__file__)),desktop_sha256=sha(a.desktop),status="FAIL")
    try:
        with tempfile.TemporaryDirectory(dir="scratch") as root, Native(a.desktop,a.out) as app:
            record["startup_s"]=app.startup_s
            paths=review(app,Path(root),record)
            recover(app,Path(root),record)
            assert record["input_sha256"]==[sha(p) for p in paths]
            record["status"]="PASS"
            print("GTK picker, keyboard navigation, relocated project, reopen and forget PASS")
    finally:
        write(a.out/"summary.json",record)


if __name__=="__main__":main()
