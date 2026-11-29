"""Live DJ integration check against a dedicated owned desktop session.

Changes its queue/playback. Ends stopped, or starts the eight-song queue with
--leave-default-playing. Does not change files or the Studio draft.
"""
import argparse,json,time,urllib.request
parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('--url',default='http://127.0.0.1:9620')
parser.add_argument('--leave-default-playing',action='store_true')
args=parser.parse_args()
def tool(name,**arguments):
    body=json.dumps(dict(jsonrpc='2.0',id=1,method='tools/call',params=dict(name=name,arguments=arguments))).encode()
    with urllib.request.urlopen(urllib.request.Request(args.url,data=body,headers={'Content-Type':'application/json'}),timeout=25) as r:reply=json.load(r)
    if 'error' in reply:raise RuntimeError(reply['error'])
    result=reply['result'];value=result.get('structuredContent') or json.loads(result['content'][0]['text'])
    if result.get('isError'):raise RuntimeError(value)
    return value
def music_state():
    s=tool('get_music_state')
    if 'session' not in s:s=tool('get_music_state',session=next(v for v in s['sessions'] if v.startswith('dj-clock-')))
    return s

def control(name,**arguments):
    state=music_state()
    return tool(name,session=state['session'],generation=state['generation'],**arguments)
def wait(predicate,seconds=15):
    end=time.monotonic()+seconds
    while time.monotonic()<end:
        state=tool('dj_state')
        if predicate(state):return state
        if not state['loading'] and ('failed' in state['status'].lower() or 'refused' in state['status'].lower()):raise RuntimeError(state)
        time.sleep(.25)
    raise RuntimeError(state)
state=tool('dj_state')
if state['active']:control('dj_stop');state=tool('dj_state')
tool('dj_queue',expected_revision=state['revision'],queue=[dict(track=i,bars=8) for i in [0,4,1]],overlap_bars=4)
try:
    tool('dj_queue',expected_revision=state['revision'],queue=[dict(track=0,bars=8)],overlap_bars=4)
except RuntimeError:pass
else:raise AssertionError('stale queue revision accepted')
control('dj_start');wait(lambda s:s['active']);print('PASS: queue installed',flush=True)
control('dj_crossfader',position=.5)
state=wait(lambda s:s['cycle']>=4 and not s['auto'])
assert all(abs(g-.70710678)<.001 for g in state['gains']),state
print('PASS: manual cue and equal-power fader',flush=True)
control('dj_mix_next')
seen=set();transition=False;end=time.monotonic()+40
while time.monotonic()<end:
    state=tool('dj_state');seen.add(state['current']);transition|=.05<state['crossfader']<.95
    if not state['active']:break
    time.sleep(.5)
assert not state['active'] and 'complete' in state['status'],state
assert seen=={0,1,2} and transition,(seen,state)
assert music_state()['transport']['paused']
print('PASS: automatic A/B/A handoffs and end-of-queue stop',flush=True)
if args.leave_default_playing:
    tool('dj_queue',expected_revision=state['revision'],queue=[dict(track=i,bars=96) for i in range(8)],overlap_bars=8)
    control('dj_start');wait(lambda s:s['active'])
    print('Full eight-song DJ queue is playing',flush=True)
