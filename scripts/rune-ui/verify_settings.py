"""Verify settings navigation, stable footer, and preview-only edit outcomes."""
import json
from pathlib import Path
import sys
root = Path(sys.argv[1])
for name, tab in [('general','general'), ('voice','voice'), ('asr','asr'), ('visibility','general'), ('voice-toggle','voice'), ('compact','voice')]:
    data = json.loads((root / (name + '.json')).read_text(encoding='utf-8'))
    nodes = {e['key']: e for e in data['elements'] if e.get('key')}
    assert not data['warnings'], (name, data['warnings'])
    assert 'page-settings' in nodes
    scroll, footer = nodes['settings-scroll-'+tab]['rect'], nodes['settings-footer']['rect']
    assert scroll[3] > 300 and footer[3] == 30 and scroll[1]+scroll[3] <= footer[1], (name,scroll,footer)
    if name == 'visibility': assert 'settings-tab-voice' not in nodes
    if tab == 'voice':
        assert nodes['settings-tts-model-value-trigger']['role'] == 'combobox'
        control = nodes['settings-chat-voice']
        track = [e for e in data['elements'] if e['path'].startswith(control['path']+'/') and abs(e['rect'][2]-38)<.1 and abs(e['rect'][3]-22)<.1]
        assert len(track)==1, name
        assert track[0]['fill'][:7].upper() == ('#2D293E' if name == 'voice-toggle' else '#7FE38C'), (name,track[0]['fill'])
    if tab == 'asr': assert nodes['settings-asr-model-value-trigger']['role']=='combobox'
    print(name+': PASS')
