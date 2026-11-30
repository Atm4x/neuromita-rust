"""Verify parity of reference geometry, navigation and draft interactions in Rune."""
import json
from pathlib import Path
import sys
root = Path(sys.argv[1])
for name, tab in [('general','general'), ('voice','voice'), ('visibility','general'), ('voice-toggle','voice'), ('compact','voice'), ('telegram','voice'), ('cloud','voice'), ('general-collapse','general')]:
    data = json.loads((root / (name + '.json')).read_text(encoding='utf-8'))
    nodes = {e['key']: e for e in data['elements'] if e.get('key')}
    assert not data['warnings'], (name, data['warnings'])
    assert 'page-settings' in nodes
    tabs = nodes['settings-tabs']['rect']
    header = nodes['settings-section-heading']['rect']
    scroll = nodes['settings-scroll-'+tab]['rect']
    assert tabs[3] == 42 and header[3] >= 48 and scroll[3] > 300, (name,tabs,header,scroll)
    assert tabs[1]+tabs[3] <= header[1] and header[1]+header[3] <= scroll[1], name
    if name == 'visibility': assert 'settings-tab-voice' not in nodes
    if name == 'general':
        assert 'settings-section-visibility' in nodes and 'settings-visible-voice' in nodes
    if name == 'general-collapse':
        assert 'settings-visible-voice' not in nodes and 'settings-general-launcher-voice' in nodes
    if name in ('voice','voice-toggle','compact'):
        assert nodes['settings-tts-model-value-trigger']['rect'][3] == 38
        assert nodes['settings-voice-set-value-trigger']['rect'][3] == 38
        assert nodes['settings-restart-tts']['rect'][3] == 38
        if name != 'compact':
            left,right=nodes['settings-local-voice']['rect'],nodes['settings-runtime']['rect']
            assert left[0]+left[2]<=right[0] and abs(left[1]-right[1])<1
            assert nodes['settings-voice-toolbar']['rect'][3] == 70
        if name != 'compact':
            control = nodes['settings-chat-voice']
            track = [e for e in data['elements'] if e['path'].startswith(control['path']+'/') and e['key']=='track']
            assert len(track)==1, name
            knob = next(e for e in data['elements'] if e['path'].startswith(control['path']+'/') and e['key']=='knob')
            # A scripted capture may occur mid-spring: the target must match the committed state.
            expected_x = control['rect'][0] + (3 if name == 'voice-toggle' else 23)
            assert abs(knob.get('target', knob['rect'])[0] - expected_x) < .1, (name,knob)
            if not track[0]['moving']:
                assert track[0]['fill'].upper() == ('#FFFFFF1E' if name == 'voice-toggle' else '#79E78CEB'), (name,track[0]['fill'])
    if name == 'telegram':
        assert 'settings-telegram-api-id-eye' in nodes and 'settings-telegram-service' in nodes
        assert 'settings-output' not in nodes
    if name == 'cloud':
        assert 'settings-cloud-profile-value' in nodes and 'settings-cloud-key-eye' in nodes and 'settings-cloud-test-start' in nodes
    print(name+': PASS')
