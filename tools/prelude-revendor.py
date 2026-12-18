#!/usr/bin/env python3
"""Merge a new mago-prelude release into `third_party/php-prelude` without losing a summary.

The set carries ~2 200 prose summaries and a few hundred lines of tag corrections in docblocks that
upstream edits too. A three-way merge of the files as they are has two failures, and the second is
silent:

- nearly every hunk upstream touches conflicts, because a summary sits beside it;
- where upstream adds a declaration next to one that carries a summary, or rearranges a class,
  `git merge-file` merges *cleanly* and puts the summary on the wrong declaration. 1.67.0 did it
  to 31 methods in `phar.php`, `zip.php`, `pdo.php` and five other files, and not one of them
  conflicted.

So the prose is taken out of the merge and put back by declaration:

    prelude-revendor.py merge OLD NEW OURS WORK
        Strips every description from the three sets (leaving tags, attributes and code), merges
        the stripped files three ways into WORK/merged, and resolves the conflicts whose shape is
        mechanical: one side changed the docblock and the other the code, or both changed different
        halves of one docblock. Prints the files that still hold a conflict; resolve those by hand.

    prelude-revendor.py prose OLD NEW OURS WORK
        Puts each declaration's description back onto the declaration of the same key in
        WORK/merged -- ours where we wrote or changed it, upstream's where upstream did -- writes
        a docblock that ends up saying exactly what upstream's says the way upstream wrote it, and
        then checks every key both ways. Prints what could not be placed (its declaration is gone)
        and any key whose description or tags are not the ones the three sets call for.

OLD and NEW are flattened releases (`assets/mago.php` and `assets/extensions/*.php` in one
directory), OURS is `third_party/php-prelude`. A key is the namespace, the class and the member, so
a declaration that moved within its class keeps its summary and one that moved to another class
does not -- that is for a person to decide, and `prose` lists it.

The parser is deliberately crude: it reads the stub set and nothing else, which is declaration-only
PHP with one docblock per declaration.
"""
import pathlib
import re
import subprocess
import sys
from dataclasses import dataclass, field

TAG = re.compile(r'^\s*\*\s*@(?!code\b|endcode\b)')
DECL = re.compile(
    r'^\s*(?:(?:final|abstract|readonly|public|protected|private|static|var)\s+)*'
    r'(?:(class|interface|trait|enum)\s+(\w+)|function\s+&?(\w+)'
    r'|const\s+(?:[\w\\|?]+\s+)?(\w+)\s*=|case\s+(\w+)|(?:[\w\\|?&()]+\s+)?\$(\w+))'
)


@dataclass
class Decl:
    line: int
    first: int  # where the declaration's attributes start, or `line`
    doc: object  # (start, end) of the docblock before it, inclusive, or None
    desc: list = field(default_factory=list)  # the description's lines, as written


def doc_parts(lines, start, end):
    """A docblock's interior, split into the description and everything from the first tag."""
    if start == end:
        inner = lines[start].strip()[3:].rsplit('*/', 1)[0].strip()
        if not inner:
            return [], []
        row = indent_of(lines[start]) + ' * ' + inner
        return ([], [row]) if TAG.match(row) else ([row], [])
    desc, rest, in_code, seen = [], [], False, False
    for line in lines[start + 1:end]:
        s = line.strip()
        if re.match(r'^\*\s*@code\b', s):
            in_code = True
        if not seen and (in_code or not TAG.match(line)):
            desc.append(line)
        else:
            seen = True
            rest.append(line)
        if re.match(r'^\*\s*@endcode\b', s):
            in_code = False
    return trim(desc), rest


def trim(rows):
    rows = lead(rows)
    while rows and rows[-1].strip() == '*':
        rows.pop()
    return rows


def lead(rows):
    """Without the blank lines a docblock's half starts with: what it ends with is upstream's."""
    rows = list(rows)
    while rows and rows[0].strip() == '*':
        rows.pop(0)
    return rows


def indent_of(line):
    return line[:len(line) - len(line.lstrip())]


def index(lines):
    """{(namespace, class, member): [Decl, ...]} -- a list, because a stub may declare twice."""
    out, i = {}, 0
    ns, cls, depth, cls_depth, fn_depth, doc, attr = '', None, 0, None, None, None, None
    while i < len(lines):
        line = lines[i]
        s = line.strip()
        if s.startswith('/**'):
            start = i
            while '*/' not in lines[i]:
                i += 1
            doc, attr = (start, i), None
            i += 1
            continue
        named = re.match(r'^namespace\s+([\w\\]+)', s)
        if named:
            ns = named.group(1)
        if s.startswith('#['):
            attr = i if attr is None else attr
            while not lines[i].rstrip().endswith(']') and i + 1 < len(lines):
                i += 1
            i += 1
            continue
        if not s:
            i += 1
            continue
        m = DECL.match(line) if fn_depth is None else None
        if m and (m.group(1) or cls is None or depth == cls_depth + 1):
            if m.group(1):
                key, cls, cls_depth = (ns, m.group(2), ''), m.group(2), depth
            elif cls is not None:
                name = m.group(3) or m.group(4) or m.group(5) or m.group(6)
                kind = 'fn' if m.group(3) else 'const' if (m.group(4) or m.group(5)) else 'prop'
                key = (ns, cls, f'{kind}:{name}')
            else:
                key = (ns, '', f'fn:{m.group(3)}' if m.group(3) else f'const:{m.group(4)}')
            found = Decl(i, attr if attr is not None else i, doc)
            if doc:
                found.desc = doc_parts(lines, *doc)[0]
            out.setdefault(key, []).append(found)
            if m.group(3):
                fn_depth = depth
        doc, attr = None, None
        depth += line.count('{') - line.count('}')
        if fn_depth is not None and depth <= fn_depth and ('}' in line or ';' in line):
            fn_depth = None
        if cls is not None and depth <= cls_depth and '}' in line:
            cls = None
        i += 1
    return out


def read(path):
    return path.read_text().split('\n') if path.exists() else []


def strip(lines):
    """The file with every description removed; a docblock left with nothing in it goes."""
    out, i = [], 0
    while i < len(lines):
        if lines[i].strip().startswith('/**'):
            start = i
            while '*/' not in lines[i]:
                i += 1
            desc, rest = doc_parts(lines, start, i)
            rest = lead(rest)
            if not desc:
                out.extend(lines[start:i + 1])
            elif rest:
                if start == i:
                    out.append(indent_of(lines[start]) + '/** ' + rest[0].strip()[2:] + ' */')
                else:
                    out += [lines[start]] + rest + [lines[i]]
            i += 1
            continue
        out.append(lines[i])
        i += 1
    return out


# -- resolving the mechanical conflicts ---------------------------------------------------------


def expand(rows):
    out = []
    for row in rows:
        one = re.match(r'^(\s*)/\*\*\s+(.*?)\s*\*/\s*$', row)
        out += [one.group(1) + '/**', one.group(1) + ' * ' + one.group(2), one.group(1) + ' */'] if one else [row]
    return out


def split_side(rows):
    """(opener, interior, closer, rest): the side's one leading docblock and what follows it."""
    rows = expand(rows)
    if rows and rows[0].strip() == '/**':
        for k, row in enumerate(rows):
            if row.strip() == '*/':
                if any(r.strip().startswith('/**') for r in rows[k + 1:]):
                    return None
                return rows[0], rows[1:k], row, rows[k + 1:]
        return None
    if any(r.strip().startswith(('/**', '*')) for r in rows):
        return None
    return None, [], None, rows


def halves(interior):
    desc, rest = doc_parts([''] + interior + [''], 0, len(interior) + 1)
    return desc, lead(rest)


def pick(ours, base, theirs):
    if ours == base:
        return theirs, True
    if theirs in (base, ours):
        return ours, True
    return None, False


def interior_only(rows):
    return all(r.strip().startswith('*') and not r.strip().startswith('*/') for r in rows)


def resolve(ours, base, theirs):
    if interior_only(ours) and interior_only(base) and interior_only(theirs):
        (do, to), (db, tb), (dt, tt) = halves(ours), halves(base), halves(theirs)
        desc, ok1 = pick(do, db, dt)
        tags, ok2 = pick(to, tb, tt)
        if not (ok1 and ok2):
            return None
        ind = indent_of((ours or theirs or base)[0])
        return desc + ([ind + '*'] if desc and tags else []) + tags
    so, sb, st = split_side(ours), split_side(base), split_side(theirs)
    if not (so and sb and st):
        return None
    (do, to), (db, tb), (dt, tt) = halves(so[1]), halves(sb[1]), halves(st[1])
    desc, ok1 = pick(do, db, dt)
    tags, ok2 = pick(to, tb, tt)
    rest, ok3 = pick(so[3], sb[3], st[3])
    if not (ok1 and ok2 and ok3):
        return None
    opener, closer = so[0] or st[0] or sb[0], so[2] or st[2] or sb[2]
    out = []
    if desc or tags:
        out = [opener] + desc + ([indent_of(opener) + ' *'] if desc and tags else []) + tags + [closer]
    return out + rest


def resolve_file(path):
    text, out, i, left = path.read_text().split('\n'), [], 0, 0
    while i < len(text):
        if not text[i].startswith('<<<<<<< ours'):
            out.append(text[i])
            i += 1
            continue
        parts, side, j = {'ours': [], 'base': [], 'theirs': []}, 'ours', i + 1
        while not text[j].startswith('>>>>>>> theirs'):
            if text[j].startswith('||||||| base'):
                side = 'base'
            elif text[j].startswith('======='):
                side = 'theirs'
            else:
                parts[side].append(text[j])
            j += 1
        merged = resolve(parts['ours'], parts['base'], parts['theirs'])
        if merged is None:
            left += 1
            out.extend(text[i:j + 1])
        else:
            out.extend(merged)
        i = j + 1
    path.write_text('\n'.join(out))
    return left


def merge(old, new, ours, work):
    sides = {'base': old, 'theirs': new, 'ours': ours}
    for name, source in sides.items():
        target = work / f'bare-{name}'
        target.mkdir(parents=True, exist_ok=True)
        for f in source.glob('*.php'):
            (target / f.name).write_text('\n'.join(strip(read(f))))
    merged = work / 'merged'
    merged.mkdir(parents=True, exist_ok=True)
    for f in sorted((work / 'bare-theirs').glob('*.php')):
        if not (ours / f.name).exists() and (old / f.name).exists():
            continue  # upstream ships it and this set leaves it out
        target = merged / f.name
        if (work / 'bare-base' / f.name).exists():
            target.write_text((work / 'bare-ours' / f.name).read_text())
            subprocess.run(['git', 'merge-file', '--diff3', '-L', 'ours', '-L', 'base', '-L', 'theirs',
                            str(target), str(work / 'bare-base' / f.name), str(f)], check=False)
            left = resolve_file(target)
            if left:
                print(f'{f.name}: {left} conflict(s) left')
        else:
            target.write_text(f.read_text())
            print(f'{f.name}: new upstream')


# -- putting the prose back ---------------------------------------------------------------------


def text_of(rows):
    return ' '.join(r.strip().lstrip('*').strip() for r in rows).strip()


def tags_of(lines, decl):
    if not decl or not decl.doc:
        return ()
    return tuple(t.strip() for t in doc_parts(lines, *decl.doc)[1] if t.strip() != '*')


def edit(lines, decl, desc):
    """The declaration's docblock with `desc` as its description."""
    ind = indent_of(lines[decl.line])
    if decl.doc is None:
        start, end, tags = decl.first, decl.first - 1, []
    else:
        start, end = decl.doc
        tags = lead(doc_parts(lines, start, end)[1])
    desc = [ind + ' ' + r.strip() if r.strip() else ind + ' *' for r in desc]
    if not desc and not tags:
        return lines[:start] + lines[end + 1:]
    body = [ind + '/**'] + desc + ([ind + ' *'] if desc and tags else []) + tags + [ind + ' */']
    return lines[:start] + body + lines[end + 1:]


def nth(ix, key, n):
    return ix[key][n] if key in ix and n < len(ix[key]) else None


def wanted_desc(o, b, t):
    do, db, dt = (text_of(d.desc) if d else '' for d in (o, b, t))
    if do == db:
        return (t.desc if t else []), dt
    return (o.desc if o else []), do


def prose(old, new, ours, work):
    lost, bad = [], 0
    for f in sorted((work / 'merged').glob('*.php')):
        lines = read(f)
        io, ib, it = index(read(ours / f.name)), index(read(old / f.name)), index(read(new / f.name))
        for key in set(io) | set(it):
            for n in range(max(len(io.get(key, [])), len(it.get(key, [])))):
                rows, _ = wanted_desc(nth(io, key, n), nth(ib, key, n), nth(it, key, n))
                if not rows:
                    continue
                here = nth(index(lines), key, n)
                if here is None:
                    lost.append(f'{f.name} {key[1]}::{key[2]}: {text_of(rows)[:70]}')
                    continue
                lines = edit(lines, here, rows)
        # A docblock that says what upstream's says is written the way upstream wrote it.
        lt = read(new / f.name)
        it = index(lt)
        changed = True
        while changed:
            changed = False
            for key, decls in index(lines).items():
                for n, d in enumerate(decls):
                    u = nth(it, key, n)
                    if not (d.doc and u and u.doc):
                        continue
                    mine, theirs = lines[d.doc[0]:d.doc[1] + 1], lt[u.doc[0]:u.doc[1] + 1]
                    same = text_of(d.desc) == text_of(u.desc) and tags_of(lines, d) == tags_of(lt, u)
                    if mine != theirs and same:
                        lines = lines[:d.doc[0]] + theirs + lines[d.doc[1] + 1:]
                        changed = True
                        break
                if changed:
                    break
        f.write_text('\n'.join(lines))
        # Every key both ways: the description the three sets call for, and upstream's tags
        # wherever this set had not changed them.
        lo, lb = read(ours / f.name), read(old / f.name)
        io, ib, ix = index(lo), index(lb), index(lines)
        for key, decls in ix.items():
            for n, x in enumerate(decls):
                o, b, t = nth(io, key, n), nth(ib, key, n), nth(it, key, n)
                _, want = wanted_desc(o, b, t)
                if text_of(x.desc) != want:
                    print(f'DESC {f.name} {key[1]}::{key[2]}: {text_of(x.desc)[:50]!r} want {want[:50]!r}')
                    bad += 1
                if tags_of(lo, o) == tags_of(lb, b) and tags_of(lines, x) != tags_of(lt, t):
                    print(f'TAGS {f.name} {key[1]}::{key[2]}: {tags_of(lines, x)} want {tags_of(lt, t)}')
                    bad += 1
    for row in lost:
        print('LOST', row)
    print(f'{bad} key(s) differ from what the three sets call for, {len(lost)} description(s) lost')


if __name__ == '__main__':
    if len(sys.argv) != 6 or sys.argv[1] not in ('merge', 'prose'):
        sys.exit(__doc__)
    command, *dirs = sys.argv[1:]
    (merge if command == 'merge' else prose)(*map(pathlib.Path, dirs))
