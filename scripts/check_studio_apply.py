"""Studio Apply runs one score; only explicitly started DJ sets crossfade."""
import json,time,urllib.request
URL='http://127.0.0.1:9637'
def tool(name,**arguments):
 b=json.dumps(dict(jsonrpc='2.0',id=1,method='tools/call',params=dict(name=name,arguments=arguments))).encode()
 with urllib.request.urlopen(urllib.request.Request(URL,data=b,headers={'Content-Type':'application/json'}),timeout=35) as response:r=json.load(response)
 assert 'error' not in r,r
 result=r['result'];value=result.get('structuredContent') or json.loads(result['content'][0]['text'])
 assert not result.get('isError'),value
 return value
def music():
 m=tool('get_music_state')
 if 'session' not in m:m=tool('get_music_state',session=next((i for i in m['sessions'] if i.startswith('dj-clock-')),m['sessions'][0]))
 return m
def wait(check):
 until=time.monotonic()+18
 while time.monotonic()<until:
  s=tool('dj_state')
  if check(s):return s
  time.sleep(.2)
 raise AssertionError(s)
s=tool('dj_state')
if not s['active']:
 m=music();tool('dj_start',session=m['session'],generation=m['generation']);s=wait(lambda s:s['active'])
tool('dj_stop',**s['transport']);before=tool('dj_state')
for track in [0,1]:
 tool('dj_select_scene',track=track)
 draft=tool('get_studio_draft')
 reply=tool('execute_studio_draft',draft_id=draft['draft_id'],expected_revision=draft['revision'],session=draft['running_session'],generation=draft['running_generation'])
 s=tool('dj_state');assert not s['active'] and not s['loading'],s
 assert s['queue']==before['queue'],s
 assert not reply['session'].startswith('dj-'),reply
 assert tool('get_music_score',session=reply['session'])['source']==draft['source']
 print(f'PASS: Studio Apply {track} executes directly without starting DJ or changing queue',flush=True)
