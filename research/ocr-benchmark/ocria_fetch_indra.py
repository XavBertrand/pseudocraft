#!/usr/bin/env python3
"""Download the pinned public Indra model files during setup, never at inference."""
import argparse
import hashlib
import json
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('model_dir', type=Path)
    p = parser.parse_args()
    conf = json.loads(Path(__file__).with_name('ocria_models.json').read_text(encoding='utf-8'))['indra']
    p.model_dir.mkdir(parents=True, exist_ok=True)
    def get(item):
        name, expect = item
        dst = p.model_dir / name
        tmp = dst.with_suffix(dst.suffix+'.tmp')
        if not (dst.is_file() and dst.stat().st_size == expect['bytes'] and
                hashlib.sha256(dst.read_bytes()).hexdigest() == expect['sha256']):
            try:
                url = f"https://huggingface.co/{conf['repo']}/resolve/{conf['revision']}/{name}"
                subprocess.run(['curl','-fsSL','--retry','2','--max-time','180',
                                url,'-o',str(tmp)],check=True)
                if (tmp.stat().st_size != expect['bytes'] or
                        hashlib.sha256(tmp.read_bytes()).hexdigest() != expect['sha256']):
                    raise RuntimeError(f'validation failed for {name}')
                tmp.replace(dst)
            finally:
                tmp.unlink(missing_ok=True)
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(get,conf['files'].items()))


if __name__ == '__main__':
    main()
