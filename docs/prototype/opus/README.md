# Togle design with one setup, one list and a terminal first

One offline page with two parts. **Design** is a working sample of the desktop and phone apps. **Research** explains each change, lists the sources, says what the Rust app already has and suggests what to build first.

The [current prototype](../README.md) is unchanged.

## Build and open

Run this from the repo root after `npm install`.

```
node docs/prototype/opus/build.mjs
```

It writes `dist-prototype/togle-opus-design.html`, which git ignores. Open the file in a browser. It needs no server and makes no network requests.

Add a part to the address to open it directly: `#today`, `#inbox`, `#calendar`, `#terminal`, `#devices`, `#phone` or `#research`. Options follow with `&`.

| Option | What it does |
| --- | --- |
| `&theme=light` or `&theme=dark` | Sets the appearance. Without it, the page follows your system. |
| `&frames=both` | Puts the phone next to the desktop. |
| `#start&kind=none` | First launch on a computer without Claude Code or Codex. |
| `#start&kind=blocked` | First launch where the company blocks Outlook for new apps. |

On the desktop, the **Geni** button in the title bar or Ctrl Shift G opens and closes Geni. Ctrl K asks a question or jumps to something.

## What is simulated

Accounts, mail, calendars, agents, shell output, free times and Geni’s answers are all sample data. Most of it is in [data.js](src/data.js). Geni knows a fixed set of requests and says so when it doesn’t know one. The clock stands at 9:15 AM on Wednesday, January 13, 2027.

## What isn’t drawn here

These parts of the current prototype still need a place in this design: live meeting notes, the meeting source picker, Quick notes, suggested follow-ups, token totals and YOLO.

## Where things are

| File | Holds |
| --- | --- |
| [store.js](src/store.js) | The state both screens share, and every action |
| [ask.js](src/ask.js), [geni.jsx](src/geni.jsx) | The requests Geni knows, and its answers |
| [shell.js](src/shell.js), [terminal.jsx](src/terminal.jsx) | The sample shell and the sessions |
| [setup.jsx](src/setup.jsx) | The first launch |
| [today.jsx](src/today.jsx), [queue.jsx](src/queue.jsx) | The list of what needs you, and the day per device |
| [inbox.jsx](src/inbox.jsx), [composer.jsx](src/composer.jsx), [calendar.jsx](src/calendar.jsx) | Mail and meetings |
| [desktop.jsx](src/desktop.jsx), [phone.jsx](src/phone.jsx), [devices.jsx](src/devices.jsx) | The two apps, the devices and Settings |
| [research.jsx](src/research.jsx) | The Research page |
