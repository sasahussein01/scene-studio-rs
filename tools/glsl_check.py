"""Static checks on the GLSL in src/gfx.rs that cargo check cannot see.

Not a compiler: it catches the mistakes that have actually cost a round trip,
a local declared twice in the same block, unbalanced braces, and a varying
the vertex shader writes that the fragment shader does not declare.
"""
import re, sys
from pathlib import Path

src = (Path(__file__).resolve().parent.parent / 'src/gfx.rs').read_text()
shaders = dict(re.findall(r'const (\w+): &str = r#"(.*?)"#;', src, re.S))
problems = []

for name, body in shaders.items():
    if body.count('{') != body.count('}'):
        problems.append('%s: braces %d open, %d close' % (name, body.count('{'), body.count('}')))

def locals_of(body):
    fn = body[body.index('void main()'):] if 'void main()' in body else body
    return re.findall(r'\b(?:vec[234]|float|int|mat[234]|bool)\s+(\w+)\s*=', fn)

for name, body in shaders.items():
    seen, dupes = set(), []
    for v in locals_of(body):
        if v in seen and v not in dupes:
            dupes.append(v)
        seen.add(v)
    if dupes:
        problems.append('%s: declared twice in main(): %s' % (name, ', '.join(dupes)))

def varyings(body, kind):
    return set(re.findall(r'^%s\s+\w+\s+(\w+)\s*;' % kind, body, re.M))

for vs, fs in (('SCENE_VS', 'SCENE_FS'), ('UI_VS', 'UI_FS'), ('POST_VS', 'POST_FS')):
    if vs not in shaders or fs not in shaders:
        continue
    outs = varyings(shaders[vs], 'out')
    ins = varyings(shaders[fs], 'in')
    if outs != ins:
        problems.append('%s -> %s: writes %s, reads %s' % (vs, fs, sorted(outs), sorted(ins)))

if problems:
    print('\n'.join(problems))
    sys.exit(1)
print('glsl static checks pass: %d shaders, braces balanced, no duplicate locals, varyings match' % len(shaders))
