"""Run against a silent desktop on 9638 opened with target/tempo-persistence-test.strudel."""
import json,time,urllib.request
from pathlib import Path

def tool(name,**arguments):
 b=json.dumps(dict(jsonrpc="2.0",id=1,method="tools/call",params=dict(name=name,arguments=arguments))).encode()
 with urllib.request.urlopen(urllib.request.Request("http://127.0.0.1:9638",data=b,headers={"Content-Type":"application/json"}),timeout=20) as response:r=json.load(response)
 result=r["result"];v=result.get("structuredContent") or json.loads(result["content"][0]["text"])
 assert not result.get("isError"),v
 return v

def wait(predicate):
 end=time.monotonic()+15
 while time.monotonic()<end:
  state=tool("get_music_state")
  if predicate(state):return state
  time.sleep(.1)
 raise AssertionError(state)

before=wait(lambda s:s.get("generation",0)>0 and s.get("cycle",0)>.2)
for bpm,top,bottom,expression in [(100,3,4,"setcpm(100/3)"),(112,6,8,"setcpm(112*8/(4*6))")]:
 state=tool("get_music_state")
 reply=tool("set_music_tempo",session=state["session"],generation=state["generation"],bpm=bpm,top=top,bottom=bottom)
 assert reply["acknowledged"],reply
 wait(lambda s:s.get("tempo",{}).get("bpm")==bpm)
 end=time.monotonic()+15
 while True:
  score=tool("get_music_score")["source"]
  if expression in score:break
  assert time.monotonic()<end,score
  time.sleep(.1)
 saved=Path("target/tempo-persistence-test.strudel").read_text()
 assert saved==score.replace("\r\n","\n")
 assert f"{bpm} BPM | {top}/{bottom}" in saved,saved
 assert saved.count("// @tempo ")==1
 state=tool("get_music_state")
 assert state["session"]==before["session"]
 assert state["cycle"]>=before["cycle"]
 print(f"PASS: {bpm} BPM {top}/{bottom}: file, comments, setcpm, snapshot and continuous clock",flush=True)
