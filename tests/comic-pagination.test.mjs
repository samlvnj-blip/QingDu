import test from "node:test";
import assert from "node:assert/strict";
import { groups, groupOf } from "../src/comic/pagination.js";
import { ComicController } from "../src/comic/controller.js";

const p=(width=600,height=900)=>({width,height});
test("comic groups keep cover, wide pages, and odd final page alone",()=>{
  const gs=groups([p(),p(),p(),p(1200,800),p(1200,800),p()]);
  assert.deepEqual(gs,[{start:0,end:0},{start:1,end:2},{start:3,end:3},{start:4,end:4},{start:5,end:5}]);
  assert.equal(groupOf(gs,2),1);assert.equal(groupOf(gs,4),3);
  assert.deepEqual(groups([p(),p(),p()],{coverSingle:false}),[{start:0,end:1},{start:2,end:2}]);
});
test("pagination handles empty through four pages with the cover enabled or disabled",()=>{
  for(let count=0;count<=4;count++){
    const pages=Array.from({length:count},()=>p());
    const on=groups(pages,{coverSingle:true}),off=groups(pages,{coverSingle:false});
    assert.equal(on.length,count===0?0:1+Math.ceil((count-1)/2));
    assert.equal(off.length,Math.ceil(count/2));
    if(count)assert.deepEqual(on[0],{start:0,end:0});
  }
});
test("cover remains single when it is wide; consecutive wide pages stay single",()=>{
  assert.deepEqual(groups([p(1200,800),p(),p()],{coverSingle:true}),[
    {start:0,end:0},{start:1,end:2},
  ]);
  assert.deepEqual(groups([p(),p(1200,800),p(1200,800),p()],{coverSingle:false}),[
    {start:0,end:0},{start:1,end:1},{start:2,end:2},{start:3,end:3},
  ]);
});
test("missing and zero dimensions are treated as portrait pages",()=>{
  assert.deepEqual(groups([{width:0,height:0},{},p()],{coverSingle:false}),[
    {start:0,end:1},{start:2,end:2},
  ]);
});
test("groupOf assigns a page in the middle of a spread to its group",()=>{
  const gs=groups([p(),p(),p(),p()],{coverSingle:false});
  assert.equal(groupOf(gs,1),0);assert.equal(groupOf(gs,2),1);
});
test("comic controller navigates, cancels stale work, and stops at end",async()=>{
  let timerId=0;const timers=new Map();const directions=[];const states=[];
  const c=new ComicController({setTimer:(fn)=>{const id=++timerId;timers.set(id,fn);return id;},clearTimer:id=>timers.delete(id),animate:async d=>{directions.push(d)},onChange:x=>states.push(x.state)});
  c.configure(3,0,"ltr");await c.next();assert.equal(c.index,1);assert.deepEqual(directions,["left"]);
  await c.next();assert.equal(c.index,2);await c.next();assert.equal(c.state,"ENDED");
  c.configure(3,2,"rtl");await c.previous();assert.equal(c.index,1);assert.equal(directions.at(-1),"left");
  c.play();assert.equal(c.state,"WAITING");assert.equal(timers.size,1);c.pause();assert.equal(timers.size,0);c.close();assert.equal(c.state,"PAUSED");
  assert.ok(states.includes("PRELOADING"));
});
test("space pause during animation finishes the group without scheduling again",async()=>{
  let finish;let timerId=0;const timers=new Map();const c=new ComicController({setTimer:fn=>{const id=++timerId;timers.set(id,fn);return id;},clearTimer:id=>timers.delete(id),animate:()=>new Promise(resolve=>{finish=resolve})});
  c.configure(3);c.play();const turn=c.next(true);c.pause();assert.equal(c.state,"ANIMATING");finish();await turn;assert.equal(c.index,1);assert.equal(c.state,"PAUSED");assert.equal(timers.size,0);
});

test("comic arrow keys map next and previous for both reading directions",async()=>{
  const originalWindow = globalThis.window;
  let args;
  globalThis.window = { __TAURI__: { core: { convertFileSrc: (path, protocol) => {
    args = [path, protocol];
    return `http://qdimg.localhost/${encodeURIComponent(path)}`;
  } } } };
  const { keyAction } = await import("../src/comic/viewer.js");
  const { comicPageUrl } = await import("../src/shared/tauri.js");
  const parsePath = (path) => {
    try {
      const parts = decodeURIComponent(path.replace(/^\/+|\/+$/g, "")).split("/");
      if (parts.length !== 2 || !/^[A-Za-z0-9_-]+$/.test(parts[0]) || !/^\d+$/.test(parts[1])) return null;
      const index = Number(parts[1]);
      return Number.isSafeInteger(index) ? [parts[0], index] : null;
    } catch { return null; }
  };
  assert.equal(keyAction("ArrowRight","ltr"),"next");
  assert.equal(keyAction("ArrowLeft","ltr"),"previous");
  assert.equal(keyAction("ArrowLeft","rtl"),"next");
  assert.equal(keyAction("ArrowRight","rtl"),"previous");
  const url = comicPageUrl("session-abc",3);
  assert.equal(url,"http://qdimg.localhost/session-abc%2F3");
  assert.deepEqual(args,["session-abc/3","qdimg"]);
  assert.deepEqual(parsePath(new URL(url).pathname),["session-abc",3]);
  assert.deepEqual(parsePath("/abc123%2F7"),["abc123",7]);
  assert.deepEqual(parsePath("/abc123%2f7"),["abc123",7]);
  assert.deepEqual(parsePath("/abc123/7"),["abc123",7]);
  for (const invalid of ["/abc123%2F","/abc123%2Fx","/ab%2Fc%2F1","/../x%2F1",""]) {
    assert.equal(parsePath(invalid),null,invalid);
  }
  if(originalWindow===undefined)delete globalThis.window;else globalThis.window=originalWindow;
});

class FakeClock {
  now=0; nextId=1; timers=new Map();
  setTimer=(fn,delay)=>{const id=this.nextId++;this.timers.set(id,{fn,at:this.now+delay});return id;};
  clearTimer=(id)=>this.timers.delete(id);
  async tick(ms){this.now+=ms;const ready=[...this.timers].filter(([,t])=>t.at<=this.now).sort((a,b)=>a[1].at-b[1].at);for(const [id,t] of ready){if(!this.timers.has(id))continue;this.timers.delete(id);await t.fn();}}
}
const microtasks=async()=>{for(let i=0;i<6;i++)await Promise.resolve();};
function makeController(clock,options={}){
  let maxTimers=0;
  const c=new ComicController({setTimer:clock.setTimer,clearTimer:clock.clearTimer,onChange:()=>{maxTimers=Math.max(maxTimers,clock.timers.size);assert.ok(clock.timers.size<=1);},...options});
  return {c,maxTimers:()=>maxTimers};
}
test("automatic playback advances five groups and never owns multiple timers",async()=>{
  const clock=new FakeClock(),{c,maxTimers}=makeController(clock,{animate:async()=>{}});c.configure(8);c.play();
  for(let i=1;i<=5;i++){assert.equal(clock.timers.size,1);await clock.tick(3000);assert.equal(c.index,i);assert.ok(clock.timers.size<=1);}
  assert.equal(maxTimers(),1);c.pause();assert.equal(clock.timers.size,0);
});
test("pause cancels the timer and resume schedules one timer",async()=>{
  const clock=new FakeClock(),{c}=makeController(clock,{animate:async()=>{}});c.configure(4);c.play();c.pause();assert.equal(clock.timers.size,0);
  c.play();assert.equal(clock.timers.size,1);await clock.tick(3000);assert.equal(c.index,1);assert.equal(clock.timers.size,1);
});
test("pausing during animation finishes that group and stays paused",async()=>{
  const clock=new FakeClock();let finish;const {c}=makeController(clock,{animate:()=>new Promise(resolve=>{finish=resolve})});
  c.configure(4);c.play();const tick=clock.tick(3000);await microtasks();assert.equal(c.state,"ANIMATING");c.pause();finish();await tick;assert.equal(c.index,1);assert.equal(c.state,"PAUSED");assert.equal(clock.timers.size,0);
});
test("interval changed during animation applies to the next wait",async()=>{
  const clock=new FakeClock();let finish;const {c}=makeController(clock,{animate:()=>new Promise(resolve=>{finish=resolve})});
  c.configure(5);c.play();const tick=clock.tick(3000);await microtasks();c.setInterval(3.5);finish();await tick;
  assert.equal(c.index,1);assert.equal(clock.timers.size,1);assert.equal([...clock.timers.values()][0].at-clock.now,3500);
});
test("comic interval accepts half seconds and clamps to 1–6 seconds",()=>{
  const c=new ComicController({});assert.equal(c.interval,3);c.setInterval(3.5);assert.equal(c.interval,3.5);c.setInterval(0.5);assert.equal(c.interval,1);c.setInterval(6.5);assert.equal(c.interval,6);
});
test("ten fast next presses during one animation advance only one group",async()=>{
  let finish;const {c}=makeController(new FakeClock(),{animate:()=>new Promise(resolve=>{finish=resolve})});c.configure(12);
  const first=c.next();for(let i=0;i<10;i++)await c.next();assert.equal(c.state,"ANIMATING");finish();await first;assert.equal(c.index,1);
});
test("animation errors retain the page and a later next retries successfully",async()=>{
  const clock=new FakeClock();let fail=true;const {c}=makeController(clock,{animate:async()=>{if(fail)throw Error("image")}});c.configure(4);
  await c.next();assert.equal(c.index,0);assert.equal(c.state,"ERROR");fail=false;await c.next();assert.equal(c.index,1);assert.equal(c.state,"PAUSED");
});
test("last group enters ENDED",async()=>{
  const {c}=makeController(new FakeClock(),{animate:async()=>{}});c.configure(2);await c.next();assert.equal(c.state,"ENDED");await c.next();assert.equal(c.state,"ENDED");
});
test("configure invalidates an in-flight animation completion",async()=>{
  let finish;const {c}=makeController(new FakeClock(),{animate:()=>new Promise(resolve=>{finish=resolve})});c.configure(5,0);
  const pending=c.next();await microtasks();c.configure(7,3);finish();await pending;assert.equal(c.index,3);assert.equal(c.count,7);assert.equal(c.state,"PAUSED");
});

test("automatic playback waits one interval at chapter end then opens the next chapter",async()=>{
  const clock=new FakeClock();let opened=0;
  const {c,maxTimers}=makeController(clock,{animate:async()=>{},autoNext:true,nextChapterAvailable:true,onNextChapter:()=>{opened++}});
  c.configure(2);c.play();await clock.tick(3000);
  assert.equal(c.index,1);assert.equal(c.state,"CHAPTER_END_WAITING");assert.equal(clock.timers.size,1);
  await clock.tick(3000);assert.equal(opened,1);assert.equal(clock.timers.size,0);assert.equal(maxTimers(),1);
});

test("space pause cancels chapter-end wait without opening the next chapter",async()=>{
  const clock=new FakeClock();let opened=0;
  const {c}=makeController(clock,{animate:async()=>{},autoNext:true,nextChapterAvailable:true,onNextChapter:()=>{opened++}});
  c.configure(2);c.play();await clock.tick(3000);assert.equal(c.state,"CHAPTER_END_WAITING");
  c.pause();assert.equal(c.state,"PAUSED");assert.equal(clock.timers.size,0);
  await clock.tick(6000);assert.equal(opened,0);
});

test("paused manual end and disabled auto-next never schedule a chapter switch",async()=>{
  const clock=new FakeClock();let opened=0;
  const {c}=makeController(clock,{animate:async()=>{},autoNext:true,nextChapterAvailable:true,onNextChapter:()=>{opened++}});
  c.configure(2);await c.next(false);assert.equal(c.state,"ENDED");assert.equal(clock.timers.size,0);
  c.configure(2);c.setAutoNext(false);c.play();await clock.tick(3000);
  assert.equal(c.state,"ENDED");assert.equal(clock.timers.size,0);
  await clock.tick(6000);assert.equal(opened,0);
});

test("no next chapter leaves automatic playback in ENDED with no timer",async()=>{
  const clock=new FakeClock();let opened=0;
  const {c}=makeController(clock,{animate:async()=>{},nextChapterAvailable:false,onNextChapter:()=>{opened++}});
  c.configure(2);c.play();await clock.tick(3000);
  assert.equal(c.state,"ENDED");assert.equal(clock.timers.size,0);assert.equal(opened,0);
});
