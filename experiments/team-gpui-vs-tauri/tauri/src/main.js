import { Terminal as Headless } from "@xterm/headless/lib-headless/xterm-headless.js";
import { Terminal } from "@xterm/xterm";
import "./style.css";

const origin = "http://127.0.0.1:8765";
const states = ["running","waiting","done"];
const size = { w:232, h:124, gapX:18, gapY:16 };
const cols = 10;
const initialPos = id => ({ x:(id % cols)*(size.w+size.gapX), y:Math.floor(id/cols)*(size.h+size.gapY) });
const label = id => "Agent "+String(id+1).padStart(3,"0");
const $ = (s, at=document) => at.querySelector(s);
$("#app").innerHTML = [
 '<header><div class="brand"><div class="monogram">L</div><div><strong>Lynx · Team</strong><small>TAURI / NATIVE DESKTOP SHELL</small></div></div>',
 '<nav class="toolbar" aria-label="Canvas controls"><button id="out" aria-label="Zoom out">−</button><output id="zoom">100%</output><button id="in" aria-label="Zoom in">+</button><button id="fit">Fit</button><button id="reset">Reset</button><button class="panel-toggle" id="toggle">Terminal</button><button id="notes" aria-expanded="false">Notes</button><button id="bench" class="suite" title="Run stress interaction sequence (F9)">Run benchmark</button></nav></header>',
 '<main><aside><div class="asideTitle"><strong>AGENTS</strong><span id="count">0</span></div><input class="filter" aria-label="Find agent" placeholder="Find agent…"><div class="list" aria-label="Team agents"></div></aside>',
 '<div class="surfaceGroup"><section class="surface" tabindex="0" aria-label="Team canvas"><div class="world"><svg class="edges" aria-hidden="true"></svg></div><div class="legend"><span><i class="dot" data-status="running"></i>Running</span><span><i class="dot" data-status="waiting"></i>Waiting</span><span><i class="dot" data-status="done"></i>Done</span></div><section class="notes" aria-label="Worktree note" hidden><div class="terminalTop"><strong>Worktree note</strong><button id="notesClose">Close</button></div><textarea aria-label="Temporary note" placeholder="Add a note for this Team…"></textarea></section></section>',
 '<section class="terminal" hidden aria-label="Focused terminal"><div class="terminalTop"><strong id="termTitle"></strong><button id="close">Back to map</button></div><div class="termHost"></div></section></div></main>',
 '<footer><span id="connection">Connecting to the local fixture…</span><span id="stats" class="num"></span><span class="fill"></span><span>Drag canvas · Wheel to zoom · Drag card header · F9 to benchmark</span></footer>'
].join("");

const world=$(".world"), edgeLayer=$(".edges"), surface=$(".surface"), list=$(".list"), pane=$(".terminal"), termHost=$(".termHost");
const model=[];
const dirty=new Set();
const view={x:0,y:0,z:1};
const limits={ min:.12,max:2.8 };
const previewRows=3;
let active=-1, screen=null, seq=0, processed=0, bytes=0, allSeen=new Set(), lastStatus="connecting";
let recentErrors=0, lost=0, initDone=false, benchmark=null, drag=null, observerFollowFit=true, lastPollMs=0;
const echoStarts = new Map();
const decoder = new TextEncoder();

const renderViewport = () => {
  world.style.transform="translate("+view.x+"px,"+view.y+"px) scale("+view.z+")";
  $("#zoom").value=Math.round(view.z*100)+"%";
};
function canvasSize(){ return {w:surface.clientWidth,h:surface.clientHeight}; }
function setPosition(node, x, y){
  node.x=x; node.y=y;
  node.card.style.transform="translate("+x+"px,"+y+"px)";
  for(const edge of node.edges){
    edge.el.setAttribute("x1",edge.a.x+size.w/2); edge.el.setAttribute("y1",edge.a.y+size.h/2);
    edge.el.setAttribute("x2",edge.b.x+size.w/2); edge.el.setAttribute("y2",edge.b.y+size.h/2);
  }
}
function fit() {
  if(!model.length) return;
  const {w,h}=canvasSize();
  const xs=model.map(n=>n.x), ys=model.map(n=>n.y);
  const x=Math.min(...xs), y=Math.min(...ys), dx=Math.max(...xs)+size.w-x, dy=Math.max(...ys)+size.h-y;
  view.z = Math.max(limits.min,Math.min(1,(w-42)/dx,(h-42)/dy));
  view.x = (w-dx*view.z)/2-x*view.z;
  view.y = (h-dy*view.z)/2-y*view.z;
  renderViewport();
}
function reset(){
  for(const n of model){const p=initialPos(n.id);setPosition(n,p.x,p.y);}
  observerFollowFit=true; fit();
}
function zoom(factor, x, y){
  const z=Math.max(limits.min,Math.min(limits.max,view.z*factor));
  view.x=x-(x-view.x)*z/view.z;
  view.y=y-(y-view.y)*z/view.z;
  view.z=z;
  observerFollowFit=false;
  renderViewport();
}
function centerAgent(n){
  const {w,h}=canvasSize();
  view.z=Math.max(view.z,.85);
  view.x=w/2-(n.x+size.w/2)*view.z;
  view.y=h/2-(n.y+size.h/2)*view.z;
  observerFollowFit=false; renderViewport();
}
const boundedEmulator = () => new Headless({ cols:80,rows:18,scrollback:120,allowProposedApi:true });
function bindState(n,status){
  if (!states.includes(status) || n.status===status) return;
  n.status=status; n.cardDot.dataset.status=status; n.listDot.dataset.status=status;
  n.cardStatus.textContent=status; n.listStatus.textContent=status;
}
function addNode(id){
  const n={id,edges:[],status:null,emu:boundedEmulator(),raw:[],rawLen:0,busy:false,historyBytes:0};
  n.card=document.createElement("article");
  n.card.className="node"; n.card.dataset.id=id;
  n.card.innerHTML='<button class="nodeHead" type="button"><i class="dot"></i><strong></strong><small></small></button><pre class="preview"></pre>';
  n.cardDot=$(".dot",n.card); n.cardStatus=$("small",n.card); n.preview=$(".preview",n.card); $("strong",n.card).textContent=label(id);
  n.preview.textContent="Waiting for output…";
  n.preview.addEventListener("dblclick",()=>select(n.id,{terminal:true,focus:true}));
  n.card.addEventListener("click",()=>{if(drag?.moved)return;select(n.id);});
  $("button",n.card).addEventListener("keydown",e=>{if(e.key==="Enter"){e.preventDefault();select(n.id,{terminal:true,focus:true});}});
  n.item=document.createElement("button"); n.item.type="button"; n.item.dataset.id=id;
  n.item.innerHTML='<i class="dot"></i><span class="agentLabel"></span><small></small>';
  n.listDot=$(".dot",n.item); n.listStatus=$("small",n.item); $(".agentLabel",n.item).textContent=label(id);
  n.item.addEventListener("click",()=>select(n.id,{center:true}));
  n.item.addEventListener("dblclick",()=>select(n.id,{terminal:true,focus:true}));
  bindState(n,"running"); model.push(n); world.append(n.card); list.append(n.item);
  const p=initialPos(id);setPosition(n,p.x,p.y);
}
function edges(){
  for(const n of model){
    const to = n.id%cols ? n.id-1 : n.id-cols;
    if(to<0) continue;
    const edge={ a:model[to], b:n, el:document.createElementNS("http://www.w3.org/2000/svg","line") };
    edge.a.edges.push(edge);edge.b.edges.push(edge); edgeLayer.append(edge.el);
    setPosition(n,n.x,n.y);
  }
}
function activateScreen(n,focus=false){
  if(!screen){
    screen=new Terminal({cols:80,rows:12,scrollback:120,fontSize:12,allowProposedApi:true,theme:{background:"#0e1522",foreground:"#d0d9eb",cursor:"#98b1ff"}});
    screen.open(termHost);
    screen.onData(text=>{if(active>=0) reportInput(active,text).catch(showError);});
  }
  screen.reset();
  for (const text of n.raw) screen.write(text);
  $("#termTitle").textContent=label(n.id)+" · Synthetic terminal";
  if (focus) screen.focus();
}
function select(id,{terminal=false,center=false,focus=false}={}){
  const n=model[id]; if(!n) return;
  const previous=model[active];
  if(previous && previous!==n){ previous.card.classList.remove("selected"); previous.item.classList.remove("selected"); }
  n.card.classList.add("selected"); n.item.classList.add("selected");
  const change=active!==id;
  active=id;
  if(terminal){ const wasHidden=pane.hidden; pane.hidden=false; if(wasHidden||change) activateScreen(n,focus);else if(focus)screen.focus(); }
  else if(!pane.hidden&&change) activateScreen(n);
  if(center) centerAgent(n);
}
function hidePanel(){pane.hidden=true;surface.focus({preventScroll:true});}
async function send(path,{method="GET",body,...rest}={}) {
  const response=await fetch(origin+path,{method, ...(body===undefined ? {}:{body:JSON.stringify(body),headers:{"content-type":"application/json"}}),cache:"no-store", ...rest});
  if(!response.ok) throw Error(method+" "+path+": "+response.status);
  return response;
}
function showError(error){
  recentErrors++;
  $("#connection").classList.add("error");
  $("#connection").textContent=String(error).slice(0,100);
}
async function reportInput(id,text){
  await send("/input",{method:"POST",body:{id,text}});
}
function write(n,row){
  const text = String(row.text??"");
  if(!text) return;
  bytes+=decoder.encode(text).length;
  n.raw.push(text); n.rawLen+=text.length;
  while (n.rawLen>8192 && n.raw.length>1) n.rawLen-=n.raw.shift().length;
  if(active===n.id&&!pane.hidden&&screen) screen.write(text);
  n.emu.write(text,()=>dirty.add(n.id));
  const matches=text.matchAll(/lynx-poc-echo-[0-9]+-[0-9]+/g);
  for(const [mark] of matches) if(echoStarts.has(mark)){
    const started=echoStarts.get(mark); echoStarts.delete(mark);
    if(benchmark) benchmark.echo.push(performance.now()-started);
  }
}
function drawPreviews(){
  for(const id of dirty){
    const n=model[id];
    const b=n.emu.buffer.active;
    const end=b.baseY+b.cursorY+1, start=Math.max(0,end-previewRows);
    const lines=[];
    for(let i=start;i<end;i++){const line=b.getLine(i); if(line)lines.push(line.translateToString(true));}
    while(lines.length && !lines[lines.length-1]) lines.pop();
    const text=lines.join("\n");
    if(n.preview.textContent!==text){n.preview.textContent=text;}
  }
  dirty.clear();
}
function applyFeed(body) {
  lost+=Number(body.lost??0);
  for(const row of body.rows??[]){
    const n=model[row.id]; if(!n) continue;
    processed++;allSeen.add(n.id);
    bindState(n,row.status); write(n,row);
  }
  seq=Number.isSafeInteger(body.seq)&&body.seq>=seq?body.seq:seq;
}
async function poll(){
  try{
    const t=performance.now();
    if(!initDone){
      const res=await send("/config",{signal:AbortSignal.timeout(1500)});
      const config=await res.json();
      const count=Math.max(1,Math.min(400,Math.floor(Number(config.count)||100)));
      for(let i=0;i<count;i++)addNode(i);
      edges();fit();select(0);$("#count").textContent=String(count);
      initDone=true;
    }
    const response=await send("/feed?after="+seq,{signal:AbortSignal.timeout(1500)});
    applyFeed(await response.json());
    lastPollMs=performance.now()-t;
    if(lastStatus!=="connected"||$("#connection").classList.contains("error")){
      $("#connection").classList.remove("error");
      $("#connection").textContent="Fixture connected"; lastStatus="connected";
    }
  }catch(error){lastStatus="error";showError(error);}
  setTimeout(poll,lastStatus==="connected"?Math.max(0,50-lastPollMs):600);
}
window.addEventListener("resize",()=>{if(observerFollowFit)fit();});
$(".filter").addEventListener("input",e=>{
  const q=e.target.value.trim().toLowerCase();
  for(const n of model)n.item.hidden=q&&!label(n.id).toLowerCase().includes(q)&&!n.status.includes(q);
});
$("#fit").onclick=()=>{observerFollowFit=true;fit();};
$("#reset").onclick=reset;
$("#toggle").onclick=()=>pane.hidden ? select(active,{terminal:true,focus:true}) : hidePanel();
$("#close").onclick=hidePanel;
function toggleNotes(show){const panel=$(".notes");panel.hidden=!show;$("#notes").setAttribute("aria-expanded",String(show));if(show)$("textarea",panel).focus();else $("#notes").focus();}
$("#notes").onclick=()=>toggleNotes($(".notes").hidden);
$("#notesClose").onclick=()=>toggleNotes(false);
$(".notes").addEventListener("pointerdown",e=>e.stopPropagation());
$(".notes").addEventListener("wheel",e=>e.stopPropagation());
const aroundCenter = factor => {const {w,h}=canvasSize(); zoom(factor,w/2,h/2);};
$("#out").onclick=()=>aroundCenter(.83); $("#in").onclick=()=>aroundCenter(1.20);
surface.addEventListener("wheel",e=>{
  e.preventDefault();
  const r=surface.getBoundingClientRect();
  zoom(Math.exp(-Math.max(-115,Math.min(115,e.deltaY))*.0017),e.clientX-r.left,e.clientY-r.top);
},{passive:false});
surface.addEventListener("pointerdown",e=>{
  if(e.button!==0&&e.button!==1)return;
  const card=e.target.closest(".node"), head=e.target.closest(".nodeHead");
  if(card&&!head&&e.button===0)return;
  const target=head&&e.button===0?model[Number(card.dataset.id)]:null;
  drag={id:e.pointerId,x:e.clientX,y:e.clientY,ox:target?.x??view.x,oy:target?.y??view.y,target,moved:false};
  if(target)select(target.id);
  else surface.classList.add("dragging");
  surface.setPointerCapture(e.pointerId);e.preventDefault();
});
surface.addEventListener("pointermove",e=>{
  if(drag?.id!==e.pointerId)return;
  const x=e.clientX-drag.x,y=e.clientY-drag.y;
  if(Math.abs(x)+Math.abs(y)>3)drag.moved=true;
  if(!drag.moved)return;
  observerFollowFit=false;
  if(drag.target)setPosition(drag.target,drag.ox+x/view.z,drag.oy+y/view.z);
  else{view.x=drag.ox+x;view.y=drag.oy+y;renderViewport();}
});
const endDrag = ()=>{surface.classList.remove("dragging");if(drag){const d=drag;setTimeout(()=>{if(drag===d)drag=null;},0);}};
surface.addEventListener("pointerup",endDrag);surface.addEventListener("pointercancel",endDrag);
document.addEventListener("keydown",e=>{
  if(e.key==="F9"&&!e.repeat){e.preventDefault();startBench();}
  if(e.key==="Escape"&&(e.shiftKey||!e.target.closest(".xterm"))&&!pane.hidden){e.preventDefault();hidePanel();}
},true);

function percentile(l,p){if(!l.length)return null;const s=[...l].sort((a,b)=>a-b);return +s[Math.ceil(s.length*p)-1].toFixed(2);}
const summarize=l=>({n:l.length,p50:percentile(l,.5),p95:percentile(l,.95),p99:percentile(l,.99),max:l.length?+Math.max(...l).toFixed(2):null});
const BENCH_MS=12000;
function startBench(){
  if(benchmark||model.length===0)return;
  if(!pane.hidden)hidePanel();
  if(!$(".notes").hidden){$(".notes").hidden=true;$("#notes").setAttribute("aria-expanded","false");}
  reset();
  benchmark={start:performance.now(),last:0,frames:[],echo:[],seq0:seq,rows0:processed,bytes0:bytes,errors0:recentErrors,lost0:lost,nextSelect:0,nextEcho:0,fit:{...view}, fit2:null};
  $("#bench").disabled=true;$("#bench").textContent="Benchmark running…";
}
function invokeBench(now){
  const b=benchmark;if(!b)return;
  if(b.last) b.frames.push(now-b.last);b.last=now;
  const ms=now-b.start;
  if(ms>=BENCH_MS){
    const result={engine:"tauri",count:model.length,elapsed_ms:ms,frame_ms:b.frames,frame_summary_ms:summarize(b.frames),frames_over_50ms:b.frames.filter(x=>x>50).length,seq_start:b.seq0,seq_end:seq,source_seq_delta:seq-b.seq0,rows:processed-b.rows0,bytes:bytes-b.bytes0,transport_errors:recentErrors-b.errors0,lost:lost-b.lost0,ever_seen_terminals:allSeen.size,echo_ms:summarize(b.echo),operations:{switches:b.nextSelect,inputs:b.nextEcho}};
    benchmark=null;echoStarts.clear();$("#bench").disabled=false;$("#bench").textContent="Run benchmark";
    console.log("POC_METRICS "+JSON.stringify(result));
    send("/metrics",{method:"POST",body:result}).catch(showError);
    return;
  }
  if(ms>=4000 && ms<8000){
    if(ms>=4000+b.nextSelect*300){select((b.nextSelect*7)%model.length,{terminal:true});b.nextSelect++;}
  } else {
    if(ms>=8000 && !b.fit2){ hidePanel(); fit(); b.fit2={...view}; }
    const base=ms>=8000?b.fit2:b.fit; const t=ms%4000;
    const factor=1.075+.125*Math.sin(t*Math.PI/2000);
    const {w,h}=canvasSize();
    view.z=base.z*factor;
    view.x=w/2-(w/2-base.x)*factor+28*Math.sin(t*Math.PI/1000);
    view.y=h/2-(h/2-base.y)*factor+20*Math.cos(t*Math.PI/1000);
    renderViewport();
  }
  if(b.nextEcho<4 && ms>=4400+b.nextEcho*1000){
    const mark="lynx-poc-echo-"+Math.floor(b.start)+"-"+b.nextEcho;
    echoStarts.set(mark,performance.now());b.nextEcho++;
    reportInput(active,mark+"\r").catch(showError);
  }
}
$("#bench").onclick=startBench;
let lastStats=0;
function frame(now){
  invokeBench(now);drawPreviews();
  if(now-lastStats>250){
    lastStats=now;
    $("#stats").textContent=processed.toLocaleString()+" chunks · "+allSeen.size+"/"+model.length+" active streams";
  }
  requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
poll();
