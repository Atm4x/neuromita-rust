"""Check reference voice contour, method padding and ASR layout/interaction trees."""
import json
from pathlib import Path
import sys

root = Path(sys.argv[1])
for name in ('cloud', 'characters', 'asr', 'interactions', 'delay', 'asr-compact'):
    data = json.loads((root / (name + '.json')).read_text(encoding='utf-8'))
    nodes = {e['key']: e for e in data['elements'] if e.get('key')}
    assert not data['warnings'], (name, data['warnings'])

    def rect(key):
        return nodes[key]['rect']

    def children(key):
        return [e for e in data['elements'] if e['path'].startswith(nodes[key]['path'] + '/')]

    if name in ('cloud', 'characters'):
        assert rect('settings-voice-methods')[2:] == [332.0, 46.0]
        for method, width in [('telegram', 104), ('local', 120), ('api', 92)]:
            key = 'settings-backend-' + method
            x, _, w, h = rect(key)
            assert (w, h) == (width, 36), (name, key, w, h)
            for e in children(key):
                if e.get('text'):
                    assert e['rect'][0] >= x + 12 - .1 and e['rect'][0]+e['rect'][2] <= x+w-12+.1, (name,key,e)
        chrome = rect('settings-cloud-characters')
        assert chrome[3] == 207 and rect('settings-cloud-voice-contour') == chrome
        selected = 'settings-cloud-character-' + ('Cappie' if name == 'characters' else 'Crazy')
        assert any(e.get('key')=='portrait' and abs(e.get('target',e['rect'])[2]-62)<.1 for e in children(selected)), name
        assert rect('settings-cloud-characters-next')[0] >= max(e['rect'][0]+e['rect'][2] for e in data['elements'] if e.get('key','').startswith('settings-cloud-character-')), name
    else:
        left, right = rect('settings-asr-behavior'), rect('settings-asr-recognition')
        assert rect('settings-asr-monitor')[1] >= max(left[1]+left[3], right[1]+right[3])
        if name == 'asr-compact':
            assert left[1]+left[3] <= right[1], (left,right)
        else:
            assert left[0]+left[2]<=right[0] and abs(left[1]-right[1])<.1, (left,right)
        assert rect('settings-asr-sample-rate')[3] >= 52
        assert rect('settings-asr-meter')[3] == 30
        if name == 'delay':
            assert 'settings-asr-delay' not in nodes
        else:
            assert rect('settings-asr-delay-value')[3] == 34
        if name == 'interactions':
            assert any(e.get('text')=='3.5' for e in children('settings-asr-delay-value'))
            assert any(e.get('text')=='Английский (en)' for e in children('settings-asr-language-value'))
    print(name + ': PASS')
