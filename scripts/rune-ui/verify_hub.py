"""Check real Rune headless AI Hub tree geometry and navigation."""
import json
from pathlib import Path
import sys
root = Path(sys.argv[1])
for name in ('catalog', 'silero', 'f5', 'cpu', 'asr', 'filter'):
    data = json.loads((root / (name + '.json')).read_text(encoding='utf-8'))
    nodes = {e['key']: e for e in data['elements'] if e.get('key')}
    assert not data['warnings'], (name, data['warnings'])
    def rect(k): return nodes[k]['rect']
    assert 'page-hub' in nodes
    if name in ('silero','f5','cpu'):
        assert 'hub-detail' in nodes and 'hub-catalog-scroll' not in nodes
        sc, ft = rect('hub-detail-scroll'), rect('hub-detail-footer')
        assert sc[3] > 300, (name, sc)
        assert ft[3] == 49, (name, ft)
        assert sc[1]+sc[3] <= ft[1]+.1
        assert ('hub-gpu-section' in nodes) == (name == 'f5'), name
        if name == 'silero': assert not any(k.startswith('hub-rvc-toggle') for k in nodes)
    else:
        assert 'hub-catalog-scroll' in nodes
        if name == 'catalog': assert 'hub-card-silero-tts' in nodes and 'hub-card-f5-tts' in nodes
        if name == 'asr': assert 'hub-card-whisper' in nodes and 'hub-card-silero-tts' not in nodes
        if name == 'filter': assert 'hub-card-silero-tts' in nodes and 'hub-card-f5-tts' not in nodes
    print(f'{name}: PASS')
