"""Finds labels that a live test looks for and that the app no longer has.

A live test finds buttons and fields by their words. This compares those words
with the texts in the Rust and Java sources, so that a changed label shows up
in a second and not after a long run on a phone or a server.

    python native/tests/live-labels.py             every live test
    python native/tests/live-labels.py reach-live  only files with this in their name
    python native/tests/live-labels.py --guesses   also labels that only a general
                                                   pattern or a test's data explains

A label counts as known when a source has it as a whole text, when a pattern
such as "Message {agent}" produces it, or when a test made it up: a title, a
profile, an answer. The JavaScript tests look at the phone, so texts that only
the desktop window has don't count there. The Python tests look at the desktop.

It also reads the labels that a test hands to a helper of its own, such as
check('Pause checks'), and the ones that it keeps under a name.
"""

import argparse
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
NATIVE = HERE.parent
SHARED = ("session/src", "reach/src", "host/src")

# The label must be the whole text, or only a part of it.
WHOLE = ("seeLabel", "tapLabel", "tapTab", "tapEditor", "countLabel", "visible", "press", "editor", "type_in",
         "seeButton", "tapButton")
PART = ("seeSummary", "seeTerminalText")
# Helpers that type or send their argument. That is a test's data, not a label.
SENDS = r"(?:type|type_in|terminalLine|terminalInput|rpc|call|send|ask|enter|fill)\((?:[^()]*\W)?"

# Words of Android, GTK and the terminal programs, not of the app.
SYSTEM = {"Allow", "Close", "Move to group ⏵"}
# Texts of earlier versions. The tests make sure that they stay away.
GONE = {"npm run"}

QUOTED = r"""'(?:\\.|[^'\\\n])*'|"(?:\\.|[^"\\\n])*"|`(?:\\.|[^`\\])*`"""


TOKEN = re.compile(
    r"""//[^\n]*|/\*.*?\*/|b?r(?P<hash>#*)"(?P<raw>.*?)"(?P=hash)|"(?P<text>(?:\\.|[^"\\])*)"|'(?:\\.[^']*|[^'\\])'""",
    re.S)
TESTS = re.compile(r"#\[cfg\([^\]]*\btest\b[^\]]*\)\]")
# What the phone and what the desktop window leave out when they are built.
ELSEWHERE = {
    True: re.compile(r'#\[cfg\((?:feature = "window"|target_os = "ios"|not\(target_os = "android"\))\)\]'),
    False: re.compile(r'#\[cfg\(not\(feature = "window"\)\)\]'),
}
MODULE = re.compile(r"^[ \t]*((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))? )?mod (\w+);", re.M)


def without(source, gate):
    """The source without the items under this condition."""
    kept, end = [], 0
    # Brackets inside texts and comments don't count.
    plain = TOKEN.sub(lambda token: " " * len(token[0]), source)
    for match in gate.finditer(source):
        if match.start() < end:
            continue
        kept.append(source[end:match.start()])
        depth, end = 0, match.end()
        # Other conditions of the same item come first.
        while more := re.match(r"\s*#\[[^\]]*\]", plain[end:]):
            end += more.end()
        while end < len(plain):
            char = plain[end]
            end += 1
            depth += (char in "{([") - (char in "})]")
            if depth < 0:
                end -= 1
                break
            if depth == 0 and (char in ";," or char == "}"):
                break
    return "".join(kept) + source[end:]


def rust_texts(source):
    """The texts of a Rust file, without its comments."""
    for match in TOKEN.finditer(source):
        if match["raw"] is not None:
            yield match["raw"]
        elif match["text"] is not None:
            text = re.sub(r"\\\n\s*", "", match["text"])
            text = re.sub(r"\\u\{([0-9a-fA-F]+)\}", lambda code: chr(int(code[1], 16)), text)
            yield re.sub(r"\\(.)", lambda char: {"n": "\n", "t": "\t"}.get(char[1], char[1]), text)


def modules(path, folder, phone):
    """A module and all below it, as this app compiles them."""
    source = without(path.read_text(encoding="utf-8"), TESTS)
    source = without(source, ELSEWHERE[phone])
    yield source
    for conditions, name in MODULE.findall(source):
        given = re.search(r'path = "([^"]+)"', conditions)
        if given:
            # A file with its own path looks for its modules beside itself.
            child = path.parent / given[1]
            below = child.parent
        else:
            child, below = folder / f"{name}.rs", folder / name
            if not child.is_file():
                child = below / "mod.rs"
        if not child.is_file():
            raise SystemExit(f"{path.name} names a module without a file: {name}")
        yield from modules(child, below, phone)


def app_texts(phone):
    roots = [NATIVE / "terminal/src/lib.rs"]
    roots += [NATIVE / "android-replay/src/lib.rs"] if phone else [NATIVE / "terminal/src/main.rs"]
    texts = set()
    for root in roots:
        for source in modules(root, root.parent, phone):
            texts.update(rust_texts(source))
    for part in SHARED:
        for path in (NATIVE / part).rglob("*.rs"):
            if path.name != "tests.rs":
                texts.update(rust_texts(without(path.read_text(encoding="utf-8"), TESTS)))
    if phone:
        for path in (NATIVE / "android").rglob("*.java"):
            if "build" not in path.parts:
                texts.update(rust_texts(path.read_text(encoding="utf-8")))
    return texts


def pattern(pieces):
    """What a text with gaps can say. Only a gap right behind a word can be
    empty, as in "session{s}" and "It runs{waits}."."""
    said = re.escape(pieces[0])
    for before, after in zip(pieces, pieces[1:]):
        said += ("(.*?)" if before[-1:].isalpha() else "(.+?)") + re.escape(after)
    return re.compile(said, re.S)


class App:
    def __init__(self, phone):
        self.texts = app_texts(phone)
        self.everything = "\0".join(self.texts)
        self.patterns, self.general = [], []
        for text in self.texts:
            pieces = re.split(r"\{[^{}]*\}", text.replace("{{", "\1").replace("}}", "\2"))
            if len(pieces) < 2:
                continue
            pieces = [piece.replace("\1", "{").replace("\2", "}") for piece in pieces]
            regex = pattern(pieces)
            letters = sum(len(re.sub(r"[\W_]", "", piece)) for piece in pieces)
            if letters >= 3:
                self.patterns.append((regex, [p for p in pieces if len(re.sub(r"[\W_]", "", p)) >= 3]))
            elif any(piece.strip() for piece in pieces):
                self.general.append(regex)

    def explains(self, words, data, depth=0):
        """Whether each part of a composed label, such as "Codex · 2 sessions",
        is a text of the app, a number, a time or a test's data."""
        words = words.strip(" ,·:")
        letters = re.search(r"[^\W\d_]", re.sub(r"\d [AP]M\b", "", words))
        if not letters or words in self.texts or data.has(words):
            return True
        counted = re.fullmatch(r"[\d,]+ (.+)", words)
        if counted and counted[1] in self.texts or any(regex.fullmatch(words) for regex, _ in self.patterns):
            return True
        if depth == 3:
            return False
        composed = filter(None, (regex.fullmatch(words) for regex in self.general))
        return any(all(self.explains(part, data, depth + 1) for part in match.groups()) for match in composed)

    def has(self, label, whole, data):
        """True, or the kind of guess that would be needed."""
        spoken = label.replace("\0", "")
        fixed = [piece for piece in label.split("\0") if piece.strip()]
        if not fixed:
            return "composed"
        if whole:
            if "\0" not in label:
                # "3 sessions" is made of a number and a word of the app.
                counted = re.fullmatch(r"[\d,]+ (.+)", label)
                if label in self.texts or counted and counted[1] in self.texts:
                    return True
                if any(regex.fullmatch(label) for regex, _ in self.patterns):
                    return True
            else:
                wanted = re.compile(".*?".join(map(re.escape, label.split("\0"))), re.S)
                for regex, pieces in self.patterns:
                    # Both have gaps. All fixed words of the app must be in the label.
                    if regex.fullmatch(label.replace("\0", "x")) or all(p.strip() in spoken for p in pieces):
                        return True
                if any(wanted.fullmatch(text) for text in self.texts if len(text) < 200):
                    return True
        else:
            if all(piece in self.everything for piece in fixed):
                return True
            if any(any(piece.strip() in label for piece in pieces) for _, pieces in self.patterns):
                return True
        return "composed" if not data.has(label) and self.explains(spoken, data) else False


def unquote(literal):
    body = literal[1:-1]
    if literal[0] == "`":
        body = re.sub(r"\$\{[^{}]*(?:\{[^{}]*\}[^{}]*)*\}", "\0", body)
    return re.sub(r"\\(.)", lambda char: {"n": "\n", "t": "\t"}.get(char[1], char[1]), body)


def arguments(text, start):
    """The arguments of a call that opens at `start`, each with its place."""
    depth, begin, found = 0, start, []
    quoted = re.compile(QUOTED)
    while start < len(text):
        literal = quoted.match(text, start)
        if literal:
            start = literal.end()
            continue
        char = text[start]
        if char in ")]}" and depth == 0 or char == "," and depth == 0:
            found.append((begin, text[begin:start]))
            begin = start + 1
            if char != ",":
                break
        depth += (char in "([{") - (char in ")]}")
        start += 1
    return found


def spoken(argument, start):
    """An argument that is one literal, with its place."""
    match = re.fullmatch(rf"(\s*)(f?)({QUOTED})\s*(\+.*)?", argument, re.S)
    if match:
        label = unquote(match[3])
        if match[2]:
            label = re.sub(r"\{[^{}]*\}", "\0", label)
        return start + match.start(3), start + match.end(3), label + ("\0" if match[4] else "")


def looks_for(name, names):
    """How code looks for the label that it has under this name."""
    return re.compile(rf"\b({names})\(\s*{name}\b|\b(named)\(\s*[\w.]+\s*,\s*{name}\b|\.(includes)\(\s*{name}\b")


def helpers(text, python):
    """The test's own functions that look for a label they are given."""
    names = "|".join(WHOLE + PART)
    if python:
        start = re.compile(r"^([ ]*)def (\w+)\(([^()]*)\):", re.M)
    else:
        start = re.compile(r"^([ ]*)(?:export )?(?:const (?=\w+ ?= ?(?:async ?)?[\w(])|(?:async )?function )"
                           r"(\w+)(?: ?= ?(?:async ?)?)?(?:\(([^()]*)\)|(\w+)(?= ?=>))", re.M)
    for match in start.finditer(text):
        # The lines that stand further in belong to it.
        end = text.find("\n", match.end())
        while end >= 0:
            line = text[end + 1:text.find("\n", end + 1)]
            if line.strip() and len(line) - len(line.lstrip()) <= len(match[1]):
                break
            end = text.find("\n", end + 1)
        body = text[match.end():end if end >= 0 else len(text)]
        given = match[3] if match[3] is not None else match[match.lastindex]
        for index, name in enumerate(re.split(r",\s*", given.strip())):
            rest = name.startswith("...")
            name = re.split(r"[=:]", name.lstrip(".*"))[0].strip()
            if not re.fullmatch(r"[a-z]\w*", name):
                continue
            used = looks_for(name, names).search(body)
            if rest and not used:
                used = re.search(rf"\b{name}\.\w+\(\(?(\w+)", body)
                used = used and looks_for(used[1], names).search(body)
            if used and not re.search(rf"(?:\b{SENDS}|\btext\s*[:=]\s*|\"type\",[^\]]*\W){name}\b", body):
                kind = next(filter(None, used.groups()))
                yield match[2], index, rest, kind == "named" or kind in WHOLE


def labels(text, python):
    """Each label of a test with its place, and whether it must be the whole text."""
    names = "|".join(WHOLE + PART)
    for match in re.finditer(rf"\b({names})\(", text):
        argument = spoken(*reversed(arguments(text, match.end())[0]))
        if argument:
            yield *argument, match[1] in WHOLE
    for match in re.finditer(r"\bnamed\(", text):
        given = arguments(text, match.end())
        argument = len(given) > 1 and spoken(*reversed(given[1]))
        if argument:
            yield *argument, True
    for match in re.finditer(r"\b(?:a|r|row|item|attributes)\.includes\(", text):
        argument = spoken(*reversed(arguments(text, match.end())[0]))
        if argument and "=" not in argument[2]:
            yield *argument, False
    own = {}
    for name, index, rest, whole in helpers(text, python):
        if name in WHOLE + PART:
            continue
        own[name] = whole
        for match in re.finditer(rf"(?<!function )(?<!def )(?<![.\w]){name}\(", text):
            given = arguments(text, match.end())[index:]
            for start, argument in given if rest else given[:1]:
                argument = spoken(argument, start)
                if argument:
                    yield *argument, whole
    # A label under a name of its own. Anything else that has a name is data.
    constant = re.compile(rf"^[ ]*(?:const )?(\w+) ?= ?(f?{QUOTED})$", re.M)
    everywhere = "|".join([names, *own])
    for match in constant.finditer(text):
        name = match[1]
        uses = len(re.findall(rf"(?<![.\w]){name}\b", text)) - 1
        looked = [next(filter(None, use)) for use in looks_for(name, everywhere).findall(text)]
        if looked and len(looked) == uses:
            whole = all(kind == "named" or own.get(kind, kind in WHOLE) for kind in looked)
            yield *spoken(match[2], match.start(2)), whole
    rows = rf"(?:\s*(?:{QUOTED})\s*,?)+"
    if python:
        loops = re.compile(rf"\bfor (\w+) in [\[(]({rows})[\])]")
    else:
        loops = re.compile(rf"\bfor \(const (\w+) of \[({rows})\]\)")
    for match in loops.finditer(text):
        around = text[max(0, match.start() - 160) if python else match.start():match.end() + 500]
        used = re.search(rf"\b({names})\(\s*{match[1]}\b", around)
        if used:
            yield from inside(text, match, 2, used[1] in WHOLE)
    lists = re.compile(rf"\[({rows})\]\s*\.\w+\(\s*(?:({names})\)|(?:async )?\(?(\w+)\)? => )")
    for match in lists.finditer(text):
        used = match[2]
        if match[3]:
            found = re.search(rf"\b({names})\(\s*{match[3]}\b", text[match.end():match.end() + 160])
            used = found and found[1]
        if used:
            yield from inside(text, match, 1, used in WHOLE)


class MadeUp:
    """The data of the tests: what is left of them without their label checks."""

    def __init__(self, texts, found):
        kept = []
        for path, text in texts.items():
            end = 0
            for start, stop, *_ in found[path]:
                if start >= end:
                    kept.append(text[end:start])
                    end = stop
            kept.append(text[end:])
        for path in [*HERE.glob("*.rs"), *NATIVE.glob("*/examples/*.rs"), *HERE.glob("*/*.java")]:
            kept.append(path.read_text(encoding="utf-8"))
        # Android's own typing command takes %s for a space.
        self.text = "\0".join(kept).replace("%s", " ")
        self.composed = []
        for match in re.finditer(rf"(f?)({QUOTED})", self.text):
            text = unquote(match[2])
            if match[1]:
                text = re.sub(r"\{[^{}]*\}", "\0", text)
            elif re.match(r"\s*\+", self.text[match.end():match.end() + 4]):
                text += "\0"
            if re.match(r".*\+\s*$", self.text[max(0, match.start() - 4):match.start()]):
                text = "\0" + text
            if "\0" in text and len(re.sub(r"[\W_]", "", text)) >= 4:
                self.composed.append(re.compile(".+?".join(map(re.escape, text.split("\0"))), re.S))

    def has(self, label):
        pieces = [piece for piece in label.split("\0") if piece.strip()]
        return all(piece in self.text for piece in pieces) or \
            any(regex.fullmatch(label.replace("\0", "x")) for regex in self.composed)


def inside(text, match, group, whole):
    for item in re.finditer(QUOTED, match[group]):
        start = match.start(group) + item.start()
        yield start, start + len(item[0]), unquote(item[0]), whole


def main():
    parser = argparse.ArgumentParser(description="Find labels of the live tests that the app no longer has.")
    parser.add_argument("names", nargs="*", help="only tests with one of these in their name")
    parser.add_argument("--guesses", action="store_true",
                        help="also list labels that only a general pattern or a test's data explains")
    options = parser.parse_args()
    apps = {phone: App(phone) for phone in (False, True)}
    files = sorted(path for path in HERE.iterdir()
                   if path.suffix in {".mjs", ".py", ".sh", ".cjs"} and path != Path(__file__).resolve())
    texts = {path: path.read_text(encoding="utf-8") for path in files}
    found = {path: sorted(set(labels(text, path.suffix == ".py"))) for path, text in texts.items()}
    data = MadeUp(texts, found)
    missing = 0
    for path in files:
        if options.names and not any(name in path.name for name in options.names):
            continue
        for start, _, label, whole in found[path]:
            known = label in SYSTEM | GONE or apps[path.suffix != ".py"].has(label, whole, data)
            if known is True:
                continue
            guess = "a general pattern" if known else ""
            if not guess and data.has(label):
                guess = "a test's data"
            if guess and not options.guesses:
                continue
            missing += 1
            line = texts[path].count("\n", 0, start) + 1
            notes = ", ".join(filter(None, ["" if whole else "a part", guess and "only in " + guess]))
            shown = label.replace("\0", "…")
            print(f"{path.name}:{line} {shown!r}" + (f" ({notes})" if notes else ""))
    print(f"{missing} labels need a look." if missing else "Every label has a source.")
    return bool(missing)


if __name__ == "__main__":
    sys.exit(main())
