# Togle design prototypes

Both prototypes are single offline pages with sample data. They need no account and send nothing.

- [Astra](astra/README.md) covers the desktop and phone workspaces, from first setup to tasks, inbox, calendar, meetings and terminals.
- [Opus](opus/README.md) has one setup, one list and starts in the terminal. A research page explains each change.

Install the packages once with `npm ci` in the root of the repository. Then build a page and open it in a browser.

```
node docs/prototype/astra/build.mjs
node docs/prototype/opus/build.mjs
```

Each build writes one HTML file to `dist-prototype`, which Git ignores.

[Product research](first-use-research.md) from December 2026 looks at how Geni can help people who use work and personal accounts. It describes the desktop and phone apps from before the Rust version.
