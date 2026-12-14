import { create } from 'zustand';
import type { CliProviderId, ProviderId } from '@/types/domain';
import { invokeSafe, isTauri } from '@/lib/tauri';

export type EdgeSide = 'left' | 'right';
export type ThemeMode = 'system' | 'dark' | 'light';
export type MotionIntensity = 'full' | 'reduced' | 'none';
export type RetentionDays = 7 | 30 | 90 | 0;
/** The island: always on screen, only when hovered at the top centre, or off. */
export type IslandMode = 'always' | 'hover' | 'off';

/**
 * Preferences. Intentionally small: every setting here exists because the
 * brief named a real decision the user owns. No setting is added to
 * compensate for a design we did not commit to.
 */
export interface Settings {
  // General
  launchAtStartup: boolean;
  /** Which side of the screen the panel sits on. */
  edge: EdgeSide;
  panelWidth: number;
  motionIntensity: MotionIntensity;
  shortcut: string;
  theme: ThemeMode;
  /** The pill at the top centre of the screen: the main way in. */
  islandMode: IslandMode;

  // Providers
  connected: Record<ProviderId, boolean>;
  /** Locally-set ceilings used to express usage as a percentage. */
  caps: Record<ProviderId, number>;
  /** Where to find each CLI's state; empty means its usual folder. */
  folders: Record<CliProviderId, string>;

  // Notifications
  notifyUsageThreshold: number;
  notifyOnUsage: boolean;
  notifyOnSessionComplete: boolean;
  notifyOnError: boolean;
  /** An agent is stuck on a tool call, usually waiting for approval. */
  notifyOnNeedsYou: boolean;
  /** A limit you were low on has reset. */
  notifyOnReset: boolean;
  /** An agent keeps failing the same command. */
  notifyOnStuck: boolean;

  // Privacy
  /** The app's only network request. Off means it never goes online. */
  checkForUpdates: boolean;

  /** Whether the first-run welcome has been completed. */
  onboarded: boolean;
  retentionDays: RetentionDays;
}

export const DEFAULT_SETTINGS: Settings = {
  launchAtStartup: false,
  edge: 'right',
  panelWidth: 880,
  motionIntensity: 'full',
  shortcut: 'CommandOrControl+Shift+Space',
  theme: 'system',
  islandMode: 'always',

  connected: {
    codex: true,
    'claude-code': true,
    'gemini-cli': true,
    chatgpt: true,
    'claude-web': true,
    gemini: true,
  },
  // Browser sites publish no limits: these are rough message counts per
  // window, which the user can correct in Settings.
  // Gemini CLI's free tier allows 1,000 model requests a day.
  caps: {
    codex: 1500,
    'claude-code': 2_000_000,
    'gemini-cli': 1000,
    chatgpt: 80,
    'claude-web': 45,
    gemini: 100,
  },
  folders: { 'claude-code': '', codex: '', 'gemini-cli': '' },

  notifyUsageThreshold: 25,
  notifyOnUsage: true,
  notifyOnSessionComplete: true,
  notifyOnError: true,
  notifyOnNeedsYou: true,
  notifyOnReset: true,
  notifyOnStuck: true,

  checkForUpdates: true,
  onboarded: false,
  retentionDays: 30,
};

const WEB_STORAGE_KEY = 'acc.settings';

/** The console layout's width range. Narrower and the two columns collide. */
export const PANEL_WIDTH = { min: 760, max: 1040, default: 880 } as const;

/**
 * Settings saved by an older build may hold a width from the narrow strip
 * layout; bring anything out of range back to a value the layout can use.
 */
function migrate(stored: Settings): Settings {
  // 0.1.0 had an on/off switch for the island; it became a mode. Opening the
  // panel from the screen edge went away when the island took its place.
  const {
    islandEnabled,
    edgeActivationEnabled: _a,
    edgeSensitivity: _b,
    edgeDwellMs: _c,
    ...settings
  } = stored as Settings & {
    islandEnabled?: boolean;
    edgeActivationEnabled?: boolean;
    edgeSensitivity?: number;
    edgeDwellMs?: number;
  };
  if (islandEnabled === false) settings.islandMode = 'off';
  // Providers added in later versions start with their defaults, not missing.
  settings.connected = { ...DEFAULT_SETTINGS.connected, ...settings.connected };
  settings.caps = { ...DEFAULT_SETTINGS.caps, ...settings.caps };
  settings.folders = { ...DEFAULT_SETTINGS.folders, ...settings.folders };
  const { panelWidth } = settings;
  if (panelWidth < PANEL_WIDTH.min || panelWidth > PANEL_WIDTH.max) {
    return { ...settings, panelWidth: PANEL_WIDTH.default };
  }
  return settings;
}

interface SettingsStore {
  settings: Settings;
  loaded: boolean;
  load: () => Promise<void>;
  set: <K extends keyof Settings>(key: K, value: Settings[K]) => void;
  setProviderConnected: (id: ProviderId, connected: boolean) => void;
  setCap: (id: ProviderId, cap: number) => void;
  reset: () => void;
}

/** Persist to SQLite through Rust in the app; to localStorage in a browser. */
async function persist(settings: Settings): Promise<void> {
  if (isTauri()) {
    await invokeSafe<void>('save_settings', { settings }, undefined);
    return;
  }
  try {
    localStorage.setItem(WEB_STORAGE_KEY, JSON.stringify(settings));
  } catch {
    // Private mode or blocked storage: preferences stay in memory this session.
  }
}

async function restore(): Promise<Settings> {
  if (isTauri()) {
    const stored = await invokeSafe<Partial<Settings> | null>('load_settings', undefined, null);
    return stored ? migrate({ ...DEFAULT_SETTINGS, ...stored }) : DEFAULT_SETTINGS;
  }
  try {
    const raw = localStorage.getItem(WEB_STORAGE_KEY);
    return raw
      ? migrate({ ...DEFAULT_SETTINGS, ...(JSON.parse(raw) as Partial<Settings>) })
      : DEFAULT_SETTINGS;
  } catch {
    return DEFAULT_SETTINGS;
  }
}

export const useSettings = create<SettingsStore>((set, get) => ({
  settings: DEFAULT_SETTINGS,
  loaded: false,

  async load() {
    const settings = await restore();
    set({ settings, loaded: true });
  },

  set(key, value) {
    const settings = { ...get().settings, [key]: value };
    set({ settings });
    void persist(settings);
  },

  setProviderConnected(id, connected) {
    const current = get().settings;
    const settings: Settings = {
      ...current,
      connected: { ...current.connected, [id]: connected },
    };
    set({ settings });
    void persist(settings);
  },

  setCap(id, cap) {
    const current = get().settings;
    const settings: Settings = { ...current, caps: { ...current.caps, [id]: Math.round(cap) } };
    set({ settings });
    void persist(settings);
  },

  reset() {
    set({ settings: DEFAULT_SETTINGS });
    void persist(DEFAULT_SETTINGS);
  },
}));

/** Selector helper so components subscribe to one field, not the whole object. */
export function useSetting<K extends keyof Settings>(key: K): Settings[K] {
  return useSettings((s) => s.settings[key]);
}
