"""Check real Rune headless tree snapshots, not pixel guesses."""
import json
from pathlib import Path
import sys

root = Path(sys.argv[1])

def inside(outer, inner):
    x, y, w, h = outer
    a, b, c, d = inner
    return a >= x-.1 and b >= y-.1 and a+c <= x+w+.1 and b+d <= y+h+.1

for name in ('home', 'home-compact', 'about', 'english', 'roundtrip', 'menu', 'settings'):
    path = root / (name + '.json')
    if not path.exists():
        continue
    data = json.loads(path.read_text(encoding='utf-8'))
    elements = {e['key']: e for e in data['elements'] if e.get('key')}
    rect = lambda k: elements[k]['rect']
    assert not data['warnings'], data['warnings']
    assert inside(rect('sidebar'), rect('sidebar-footer'))
    assert inside(rect('nav-scroll'), rect('nav-about'))
    assert inside(rect('app-shell'), rect('page-host'))
    if name == 'about':
        assert 'page-about' in elements and 'page-home' not in elements
        assert inside(rect('page-host'), rect('about-footer'))
    elif name == 'settings':
        assert 'page-settings' in elements
        assert rect('settings-scroll')[1]+rect('settings-scroll')[3] <= rect('settings-footer')[1]+.1
    else:
        assert 'page-home' in elements and 'page-about' not in elements
        for key in ('play-controls', 'releases-card', 'status-rust', 'status-unity'):
            assert inside(rect('page-host'), rect(key)), key
        assert rect('status-rust')[3] < rect('play-controls')[3]
        assert rect('status-unity')[3] < rect('play-controls')[3]
        assert inside(rect('play-controls'), rect('play'))
        assert inside(rect('play-controls'), rect('play-more'))
        assert abs(rect('play')[0]+rect('play')[2]+1-rect('play-more')[0]) < .1
        assert rect('play-controls')[0]+rect('play-controls')[2] <= rect('releases-card')[0]
        if name == 'menu':
            assert 'play-menu' in elements
        expected = {'roundtrip':'Остановить','english':'Play'}.get(name,'Играть')
        assert elements['play']['label'] == expected, elements['play']['label']
        if name == 'english':
            assert elements['nav-home']['label'] == 'Home'
    print(name + ': PASS')
