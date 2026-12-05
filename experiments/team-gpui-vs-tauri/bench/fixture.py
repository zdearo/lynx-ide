#!/usr/bin/env python3
"""Local, deterministic PTY workload for the two Lynx Team renderers. No network except loopback."""
import argparse, collections, errno, fcntl, http.server, json, os, pty, random
import itertools, select, selectors, struct, subprocess, sys, termios, threading, time, tty
from urllib.parse import parse_qs, urlparse

def agent(index, rate):
    rng=random.Random(index+31)
    os.set_blocking(0,False)
    os.set_blocking(1,False)
    step=0
    due=time.monotonic()+index*0.0007
    interval=1/rate if rate else 1e9
    while True:
        try:
            data=os.read(0,1024)
            if data: os.write(1,b'\x1b[32m> '+data+b'\x1b[0m\r\n')
        except BlockingIOError: pass
        now=time.monotonic()
        if rate and now>=due:
            verb=["reading","planning","editing","building","checking","reviewing"][step%6]
            color=[36,33,35,32,34,37][step%6]
            lines=[f"\x1b[{color}m[{index:03}/{step:05}]\x1b[0m {verb} src/task_{rng.randrange(200):03}.rs"]
            if step%4==0: lines.extend(["  · processing worktree changes","  · validating console output","  · awaiting next operation"])
            try: os.write(1,("\r\n".join(lines)+"\r\n").encode())
            except BlockingIOError: pass
            due+=interval
            if due<now-interval: due=now+interval
            step+=1
        select.select([0],[],[],max(0,due-time.monotonic()) if rate else .5)

class Fixture:
    def __init__(self,count,rate,metrics):
        self.count,self.rate,self.metrics=count,rate,metrics
        self.lock=threading.Lock()
        self.seq=0
        self.bytes=0
        self.history=collections.deque(maxlen=30000)
        self.pairs=[]
        self.selector=selectors.DefaultSelector()
        self.stop=False
        for i in range(count):
            master,slave=pty.openpty()
            tty.setraw(slave)
            fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack("HHHH",24,80,0,0))
            proc=subprocess.Popen([sys.executable,__file__,"--agent",str(i),"--rate",str(rate)],stdin=slave,stdout=slave,stderr=slave,close_fds=True,start_new_session=True)
            os.close(slave)
            os.set_blocking(master,False)
            self.selector.register(master,selectors.EVENT_READ,i)
            self.pairs.append((master,proc))
            self.add(i,f"\x1b[36mAgent {i+1:03}\x1b[0m ready\r\n")
        self.thread=threading.Thread(target=self.read,daemon=True)
        self.thread.start()

    def add(self,i,data):
        with self.lock:
            self.seq+=1
            self.bytes+=len(data.encode("utf-8"))
            status=("waiting" if i%17==0 else "done" if i%29==0 else "running")
            self.history.append((self.seq,{"id":i,"text":data,"status":status}))

    def read(self):
        import codecs
        decoders=[codecs.getincrementaldecoder("utf-8")("replace") for _ in self.pairs]
        while not self.stop:
            for key,_ in self.selector.select(.08):
                try: data=os.read(key.fd,8192)
                except BlockingIOError: continue
                except OSError as e:
                    if e.errno!=errno.EIO: raise
                    data=b""
                if not data:
                    self.selector.unregister(key.fd)
                    continue
                s=decoders[key.data].decode(data)
                if s: self.add(key.data,s)

    def feed(self,after):
        with self.lock:
            end=self.seq
            n=min(len(self.history),max(0,end-after))
            return {"seq":end,"rows":[r for _,r in reversed(list(itertools.islice(reversed(self.history),n)))] if n else [],
                    "lost": max(0,end-after-len(self.history))}

    def close(self):
        self.stop=True
        self.thread.join(timeout=1)
        for fd,p in self.pairs:
            if p.poll() is None: p.terminate()
            os.close(fd)
        for _,p in self.pairs:
            try: p.wait(timeout=1)
            except subprocess.TimeoutExpired: p.kill()
        self.selector.close()

def server(args):
    fixture=Fixture(args.count,args.rate,args.metrics)
    class Handler(http.server.BaseHTTPRequestHandler):
        protocol_version="HTTP/1.1"
        def log_message(self,*args): pass
        def reply(self,obj,code=200):
            enc=json.dumps(obj,separators=(",",":"),ensure_ascii=False).encode()
            self.send_response(code)
            self.send_header("Access-Control-Allow-Origin","*")
            self.send_header("Access-Control-Allow-Methods","GET, POST, OPTIONS")
            self.send_header("Access-Control-Allow-Headers","content-type")
            self.send_header("Content-Type","application/json; charset=utf-8")
            self.send_header("Content-Length",str(len(enc)))
            self.end_headers()
            try: self.wfile.write(enc)
            except (BrokenPipeError,ConnectionResetError): pass
        def do_OPTIONS(self): self.reply({})
        def do_GET(self):
            u=urlparse(self.path)
            if u.path=="/feed":
                try: after=max(0,int(parse_qs(u.query).get("after",["0"])[0]))
                except ValueError: return self.reply({"error":"invalid cursor"},400)
                return self.reply(fixture.feed(after))
            if u.path=="/config": return self.reply({"count":fixture.count,"rate":fixture.rate})
            if u.path=="/stats":
                with fixture.lock: seq,size=fixture.seq,fixture.bytes
                return self.reply({"seq":seq,"bytes":size,"live":sum(p.poll() is None for _,p in fixture.pairs)})
            self.reply({},404)
        def do_POST(self):
            try:
                n=int(self.headers.get("Content-Length","0"))
                if not 0<n<4_000_000: raise ValueError
                body=json.loads(self.rfile.read(n))
                if self.path=="/metrics":
                    with fixture.lock,open(fixture.metrics,"a",encoding="utf-8") as f:
                        f.write(json.dumps(body)+"\n")
                elif self.path=="/input":
                    i,s=int(body["id"]),body["text"]
                    if not 0<=i<fixture.count or not isinstance(s,str): raise ValueError
                    os.write(fixture.pairs[i][0],s[:1024].encode())
                else: return self.reply({},404)
                self.reply({"ok":True})
            except (ValueError,TypeError,KeyError,OSError): self.reply({"ok":False},400)
    httpd=http.server.ThreadingHTTPServer(("127.0.0.1",args.port),Handler)
    import signal
    signal.signal(signal.SIGTERM,lambda *_: threading.Thread(target=httpd.shutdown,daemon=True).start())
    try: httpd.serve_forever()
    finally: httpd.server_close(); fixture.close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--count",type=int,default=100)
    p.add_argument("--rate",type=float,default=5)
    p.add_argument("--port",type=int,default=8765)
    p.add_argument("--metrics",default="metrics.jsonl")
    p.add_argument("--agent",type=int)
    a=p.parse_args()
    if a.agent is not None: agent(a.agent,a.rate)
    else: server(a)
