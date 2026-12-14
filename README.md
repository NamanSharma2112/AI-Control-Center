# AI Control Center

A lightweight desktop utility that answers three questions from anywhere on the
desktop, in about two seconds:

1. **How much AI usage do I have left?**
2. **What are my AI agents doing right now?**
3. **What have my agents been doing recently?**

It covers coding agents on your computer (**Claude Code**, **Codex**, **Gemini
CLI**) and chats in your browser (**ChatGPT**, **Claude**, **Gemini**), live.

A small island at the top centre of your screen, with a ghost that shows how
your agents are doing (thinking, working, waiting on you, stuck, done), says the
one thing that matters right now. Hover it for every agent and how much usage is
left; click it for the full panel with usage, every running agent session, and
a feed of what just happened. It lives in the tray / menu bar and has no main
window.

Windows 11 and macOS. Local-first: no backend, no account, no API keys, no
telemetry.

## Download

[![Download for Windows](https://img.shields.io/badge/Download_for-Windows-0078D4?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/NamanSharma2112/AI-Control-Center/releases/latest/download/AI-Control-Center-Windows-setup.exe)
&nbsp;
[![Download for Mac](https://img.shields.io/badge/Download_for-Mac-000000?style=for-the-badge&logo=apple&logoColor=white)](https://github.com/NamanSharma2112/AI-Control-Center/releases/latest/download/AI-Control-Center-macOS.dmg)

Open the file you downloaded and follow the prompts. There is nothing else to
install: the installer includes everything the app needs.

---

## Install

1. Press the button for your computer above.
   - **Mac:** open the `.dmg` and drag **AI Control Center** into Applications.
   - **Windows:** run the `.exe`. It installs for your user only, so it never
     asks for administrator rights, and it includes the web-view component the
     app draws with, so nothing else needs installing first.
2. Open **AI Control Center**. The panel appears with a short welcome, which
   shows what it found and how to connect your browser (see *Connect your AI*).
3. From then on it lives at the top of your screen and in the menu bar (Mac) or
   system tray (Windows). Hover the island for details, click it for the full
   panel, or press **⌘⇧Space** / **Ctrl+Shift+Space**. The island's **×** hides
   it; **Show island** in the tray menu brings it back. In Settings it can also
   stay hidden until you move the cursor to the top centre of the screen.

**If you see a security warning on first open:** current builds are not
code-signed yet, so both systems ask you to confirm once.
- **Mac:** "cannot be opened because the developer cannot be verified". Close
  the message, then right-click the app → **Open** → **Open**. (If there is no
  Open button: System Settings → Privacy & Security → scroll down → **Open
  Anyway**.)
  If macOS says the app "is damaged and can't be opened", it is the download
  quarantine flag, not the app: run
  `xattr -cr "/Applications/AI Control Center.app"` in Terminal once, then open it.
- **Windows:** "Windows protected your PC". Choose **More info** → **Run anyway**.

You only need to do this once.

**Connecting your agents:** nothing to connect. If you use
[Claude Code](https://docs.claude.com/en/docs/claude-code) or
[Codex](https://github.com/openai/codex), their sessions appear automatically,
because the app reads the session files those tools already keep on your
computer. No sign-in, no API keys. It cannot see Claude or ChatGPT used in a web
browser, because those don't save anything locally.

**Instant alerts (optional, recommended):** in **Settings → Instant alerts**,
press **Connect** next to Claude Code and Codex. This adds a small entry to their
own config (`~/.claude/settings.json`, `~/.codex/config.toml`) so they tell the
app the moment they need you or finish, instead of the app inferring it from
silence. Your existing hooks are left alone, a backup of each file is kept, and
**Disconnect** removes only what was added. Codex only reports finishing, so its
"needs you" is still inferred.

**What it tells you:**
- an agent **needs you** (a permission prompt) or has **finished**;
- an agent **looks stuck**: the same command failing three or more times;
- a provider is **available again** when a limit you were low on resets;
- usage is running low.

These appear as toasts while the panel is open and as Windows/macOS
notifications while it is hidden. Each can be switched off in Settings.

**Go to terminal** on an agent brings its own terminal window (Windows Terminal,
VS Code, Terminal, iTerm…) to the front; if that window can't be found it opens a
new terminal in the project instead.

**About "% left":** providers don't let other apps read plan limits, so the app
counts your usage locally and compares it with a limit you set in
**Settings → Plan limits**. If you don't know your limit, use the panel until you
hit it, then press *Set it to current usage*.

## Running from source

```bash
npm install
npm run app:dev      # Tauri dev: Rust shell + Vite webview
npm run app:build    # production bundle for the current platform
```

Frontend-only (useful for UI work; falls back to sample data because a browser
has no local CLI state to read):

```bash
npm run dev
```

Checks:

```bash
npm run typecheck                      # tsc, no emit
cd src-tauri && cargo test && cargo clippy
```

### Platform build prerequisites

- **macOS** — Xcode command line tools.
- **Windows** — the MSVC build tools and WebView2 (present on Windows 11).
- **Linux** (dev only; not a shipping target) — `libwebkit2gtk-4.1-dev`,
  `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`.

---

## Connect your AI

Open the panel and press the plug button (or **Settings → Connections**).

**Coding agents on this computer connect by themselves.** Install the app and
Claude Code, Codex and Gemini CLI appear as soon as you have run them once,
live, with nothing to set up. On Windows the app also finds them inside WSL
(it looks in running distributions only, so it never starts one). The
Connections screen shows where the app is looking and how many sessions it
found. If a CLI keeps its files somewhere else, choose **Use a folder** and
paste its path. `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and `GEMINI_CLI_HOME` are
honoured too.

**Chats in your browser need one manual step.** Browsers only let an app
install an extension silently when it comes from their store, so ChatGPT,
Claude.ai and Gemini in the browser need the companion extension added once
(Chrome, Edge, Brave and other Chromium browsers):

1. In Connections, press **Get the extension**. The app puts it in
   *Documents › AI Control Center › browser-extension* and opens that folder.
   (It is also attached to every release as `AI-Control-Center-Browser-Extension.zip`.)
2. Open `chrome://extensions`, switch on **Developer mode**, click **Load
   unpacked** and choose that folder.
3. Click the extension's icon, press **Connect to the app**, and click
   **Allow** in AI Control Center.

From then on, every open ChatGPT, Claude or Gemini tab shows up: whether it is
writing a reply, how many messages you have sent in the current window, and
when a site says you have hit its limit (with the reset time it gives).

## Where the data comes from

| Source | Read from |
|---|---|
| Claude Code | `~/.claude/projects/**/*.jsonl` (or your folder, or `$CLAUDE_CONFIG_DIR`) |
| Codex | `~/.codex/sessions/**/*.jsonl` (or your folder, or `$CODEX_HOME`) |
| Gemini CLI | `~/.gemini/tmp/*/chats/*.jsonl` (or your folder, or `$GEMINI_CLI_HOME/.gemini`) |
| ChatGPT, Claude, Gemini | the browser extension, over `127.0.0.1` only |

The CLIs keep their own session history on disk as newline-delimited JSON; the
adapters read those files, and that is all they do.

The browser extension looks at exactly two things on those three sites:
whether the site's own **Stop** button is on screen (a reply is being written),
and whether a notice on the page says you have reached your **usage limit**. It
never reads your messages, the model's replies or chat titles, and it sends
those two signals only to the app on this computer. Message counts for the
browser sites are counts of replies against a limit you can set (Settings →
Plan limits), labelled *est.*; the sites publish no figures of their own.

**Not done, ever:** reading conversation content, reading browser cookies or
storage, bypassing authentication, or sending activity anywhere.

### Provenance

Neither provider publishes a usage API, so usage figures here are counted
locally from the user's own transcripts against a ceiling set in Settings.
Every value carries a `source` and the UI renders it:

| Source | Meaning | Shown as |
|---|---|---|
| `provider` | The provider reported this figure | *(no mark — this is the baseline)* |
| `local` | Counted from local state on this machine | `local` |
| `estimated` | Derived or inferred | `est.` |

A locally derived number is never presented as an official one. If a provider
ships a usage API later, its adapter returns `source: "provider"` and the mark
disappears on its own.

---

## Architecture

```
src/
  types/domain.ts          normalized model the UI consumes
  providers/
    ProviderAdapter.ts     the capability contract
    registry.ts            picks live vs. mock per provider
    mock/                  sample data; makes the UI reviewable offline
    local/                 real adapters over the Rust commands
  store/                   zustand: app view model + settings
  lib/derive.ts            pure derivations (history, projects, day rollup)
  lib/motion.ts            the motion system
  components/              panel, dashboard, settings
  styles/tokens.css        the design tokens, both themes

src-tauri/src/
  providers.rs             bounded local transcript scanning
  window.rs                panel placement, show/hide, summon source
  island.rs                the island window and its hover tracking
  shortcut.rs  tray.rs  watcher.rs  db.rs  secrets.rs  commands.rs
```

### Adding a provider

1. Implement `ProviderAdapter` (`getStatus`, `getUsage`, `getLimits`,
   `getSessions`, `getRecentActivity`; optionally `stopSession`, `subscribe`).
2. Add it to `src/providers/registry.ts`.

No component changes. The UI only ever reads the normalized model, so a new
provider appears in the usage list, the agent feed, the timeline, the project
breakdown and the history plot without touching any of them.

```ts
{
  provider: { id: "codex", name: "Codex", status: "active", connected: true },
  usage:    { percentage: 22, remaining: 1170, resetAt: 1761..., source: "local" },
  sessions: [{ project: "opspulse", currentActivity: "Running tests", ... }],
}
```

---

## Releasing

See [RELEASING.md](RELEASING.md): tag a version and GitHub builds the Mac and
Windows installers. Code signing and auto-update switch on when you add their
secrets.

## Security

- Credentials go to the OS keychain (Keychain / Credential Manager / Secret
  Service) and **never** to SQLite, a config file, a log, or the UI. The only
  question the webview may ask is whether a credential exists — `has_credential`
  returns a boolean; nothing returns a secret.
- The webview holds no filesystem, shell or HTTP permission. Every local read
  happens in Rust behind a named command (`src-tauri/capabilities/default.json`).
- `open_path` and `open_terminal` accept only a directory that exists, and pass
  it as an argument to a fixed program rather than interpolating it into a
  shell string.
- The browser bridge listens on `127.0.0.1` only (ports 47821–47824). It
  refuses requests from web pages (by `Origin`) and any `Host` other than the
  loopback address (DNS rebinding). A browser must be approved by you in the
  app before it gets a token; the token is kept in the OS keychain and checked
  in constant time on every request. **Disconnect browsers** in Connections
  destroys it.
- A strict CSP is set in `tauri.conf.json`. The only network request is the
  optional update check (one static file from GitHub Releases, no user data),
  which can be turned off in Settings and exists only in builds with an update
  signing key.

## Performance

It is a background utility, so idle cost is a design constraint rather than an
optimization:

- **No polling.** A debounced file watcher drives refreshes, and it drops events
  entirely while the panel is hidden.
- **Adaptive hover sampling.** The island samples the cursor every 300ms while it
  is far from the top of the screen, every 40ms near it, and the thread parks
  when the island is off.
- **Bounded reads.** Transcripts are filtered by mtime before being opened, at
  most 24 are read, and each is read as a 64KB tail plus one head line — never
  whole.
- **Nothing animates at rest**, and the elapsed-time clock is a single shared
  interval that only runs while a session is actually counting.

## Design

`DESIGN.md` holds the visual system ("Console": a floating two-column panel,
true-neutral surfaces, one color per category used everywhere that category
appears, dark-first with a real light theme). `PRODUCT.md` holds the product
record.

- **Left:** a card per category (Claude Code, Codex, Agent sessions) with usage
  left and a seven-day chart. Hover a card and its slice of the weekly split
  lights up on the right, and the reverse.
- **Right:** a one-sentence forecast ("At that pace Claude Code runs out in
  1h 21m, before it resets in 1h 50m. est."), the week's split by provider, and
  the agents. Select an agent to open its status: every step it took, how long
  each took, and the actions that genuinely work for it.

Two things the design deliberately does not show, because they would not be
true: a step total ("Step 5 of 6" — a live agent has none) and Approve or Pause
buttons (neither CLI accepts them from another process). A waiting agent offers
*Respond in terminal* instead.

Motion has one authored moment: the panel arriving from the edge while its
charts draw in. A keyboard-summoned open deliberately has **no** entrance — it
is a high-frequency action, and 300ms between the keypress and the answer every
time is worse than no animation. `prefers-reduced-motion` is honored, and
Settings can reduce or disable motion outright.
