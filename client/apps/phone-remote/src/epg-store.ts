import type { ChannelSummary, EpgProgram } from '@tvos/protocol';

export const EPG_DB_NAME = 'tvos_epg_v1';
export const EPG_DB_VERSION = 1;
export const CHANNELS_STORE = 'channels';
export const PROGRAMS_STORE = 'programs';
export const EPG_RETENTION_MS = 7 * 86_400_000;

export interface EpgChannelHit {
  kind: 'channel';
  channel: ChannelSummary;
  score: number;
}

export interface EpgProgramHit {
  kind: 'program';
  program: EpgProgram;
  channel: ChannelSummary | null;
  score: number;
}

export type EpgSearchHit = EpgChannelHit | EpgProgramHit;

export interface EpgSearchResult {
  query: string;
  channels: ChannelSummary[];
  programs: Array<{
    program: EpgProgram;
    channel: ChannelSummary | null;
  }>;
  totalCount: number;
  durationMs: number;
}

export interface EpgStoreStats {
  channelCount: number;
  programCount: number;
  indexedDbAvailable: boolean;
  hydratedFromDb: boolean;
  lastSearchMs: number | null;
}

interface IndexedChannelRecord {
  channel: ChannelSummary;
  normTitle: string;
  numberStr: string;
  tokens: string[];
}

interface IndexedProgramRecord {
  program: EpgProgram;
  normTitle: string;
  normSubtitle: string;
  normChannelTitle: string;
  tokens: string[];
}

function nowPerfMs(): number {
  if (typeof performance !== 'undefined' && typeof performance.now === 'function') {
    return performance.now();
  }
  return Date.now();
}

export function normalizeSearchText(text: string): string {
  return text
    .toLowerCase()
    .replace(/ё/g, 'е')
    .replace(/[’'`"]/g, '')
    .replace(/\s+/g, ' ')
    .trim();
}

function tokenize(norm: string): string[] {
  if (!norm) return [];
  return norm.split(/[\s.,:;!?/\\()\-–—·]+/).filter(Boolean);
}

function bigramsOf(norm: string): string[] {
  if (norm.length < 2) return norm ? [norm] : [];
  const out: string[] = [];
  for (let i = 0; i < norm.length - 1; i += 1) {
    out.push(norm.slice(i, i + 2));
  }
  return out;
}

export class EpgLocalStore {
  private readonly channelsById = new Map<string, IndexedChannelRecord>();
  private readonly programsById = new Map<string, IndexedProgramRecord>();
  private readonly programsByChannel = new Map<string, Set<string>>();
  private readonly bigramToProgramIds = new Map<string, Set<string>>();

  private dbPromise: Promise<IDBDatabase | null> | null = null;
  private hydratedFromDb = false;
  private lastSearchMs: number | null = null;

  isIndexedDbAvailable(): boolean {
    return typeof indexedDB !== 'undefined' && indexedDB !== null;
  }

  async hydrateFromIndexedDb(): Promise<boolean> {
    const db = await this.openDb();
    if (!db) return false;

    try {
      const [channels, programs] = await Promise.all([
        this.readAllFromStore<ChannelSummary>(db, CHANNELS_STORE),
        this.readAllFromStore<EpgProgram>(db, PROGRAMS_STORE),
      ]);
      if (channels.length > 0) {
        this.indexChannels(channels);
      }
      if (programs.length > 0) {
        this.indexPrograms(programs);
        this.pruneExpired();
      }
      this.hydratedFromDb = true;
      return channels.length > 0 || programs.length > 0;
    } catch {
      // Ignore IDB read errors; in-memory index remains active
      return false;
    }
  }

  upsertChannels(channels: readonly ChannelSummary[]): void {
    if (channels.length === 0) return;
    this.indexChannels(channels);
    void this.persistRecords(CHANNELS_STORE, channels);
  }

  upsertPrograms(programs: readonly EpgProgram[]): void {
    if (programs.length === 0) return;
    this.indexPrograms(programs);
    void this.persistRecords(PROGRAMS_STORE, programs);
  }

  /**
   * Prune EPG programs whose endMs is older than `nowMs - maxAgeMs` (default 7 days)
   * from both in-memory indexes and IndexedDB.
   */
  pruneExpired(nowMs = Date.now(), maxAgeMs = EPG_RETENTION_MS): number {
    const cutoff = nowMs - Math.max(0, maxAgeMs);
    const expiredIds: string[] = [];

    for (const [id, rec] of this.programsById.entries()) {
      if (rec.program.endMs < cutoff) {
        expiredIds.push(id);
        this.removeProgramFromBigrams(id, rec);
        const chSet = this.programsByChannel.get(rec.program.channelId);
        if (chSet) {
          chSet.delete(id);
          if (chSet.size === 0) {
            this.programsByChannel.delete(rec.program.channelId);
          }
        }
      }
    }

    for (const id of expiredIds) {
      this.programsById.delete(id);
    }

    if (expiredIds.length > 0) {
      void this.deleteRecords(PROGRAMS_STORE, expiredIds);
    }
    return expiredIds.length;
  }

  async flushToIndexedDb(): Promise<void> {
    const db = await this.openDb();
    if (!db) return;
    const channels = Array.from(this.channelsById.values()).map((r) => r.channel);
    const programs = Array.from(this.programsById.values()).map((r) => r.program);
    await this.persistRecords(CHANNELS_STORE, channels);
    await this.persistRecords(PROGRAMS_STORE, programs);
  }

  getChannel(channelId: string): ChannelSummary | null {
    return this.channelsById.get(channelId)?.channel ?? null;
  }

  getAllChannels(): ChannelSummary[] {
    return Array.from(this.channelsById.values())
      .map((r) => r.channel)
      .sort((a, b) => a.number - b.number);
  }

  getProgramsForChannel(channelId: string): EpgProgram[] {
    const ids = this.programsByChannel.get(channelId);
    if (!ids || ids.size === 0) return [];
    const list: EpgProgram[] = [];
    for (const id of ids) {
      const rec = this.programsById.get(id);
      if (rec) list.push(rec.program);
    }
    return list.sort((a, b) => a.startMs - b.startMs || a.endMs - b.endMs);
  }

  getAllPrograms(): EpgProgram[] {
    return Array.from(this.programsById.values()).map((r) => r.program);
  }

  /**
   * Synchronous local-first search across in-memory normalized bigram/substring index.
   * Designed to finish in < 5 ms over 500+ EPG programs.
   */
  search(query: string, limit = 40): EpgSearchResult {
    const t0 = nowPerfMs();
    const normQuery = normalizeSearchText(query);

    if (!normQuery) {
      const channels = this.getAllChannels().slice(0, limit);
      const durationMs = Math.max(0, Number((nowPerfMs() - t0).toFixed(2)));
      this.lastSearchMs = durationMs;
      return {
        query,
        channels,
        programs: [],
        totalCount: channels.length,
        durationMs,
      };
    }

    const queryTokens = tokenize(normQuery);
    const channelHits: EpgChannelHit[] = [];

    for (const rec of this.channelsById.values()) {
      let score = 0;
      if (rec.numberStr === normQuery) {
        score = 120;
      } else if (rec.normTitle === normQuery) {
        score = 110;
      } else if (rec.normTitle.startsWith(normQuery)) {
        score = 90;
      } else if (rec.normTitle.includes(normQuery)) {
        score = 70;
      } else if (
        queryTokens.length > 1 &&
        queryTokens.every((tok) => rec.normTitle.includes(tok))
      ) {
        score = 60;
      }
      if (score > 0) {
        channelHits.push({ kind: 'channel', channel: rec.channel, score });
      }
    }

    channelHits.sort(
      (a, b) => b.score - a.score || a.channel.number - b.channel.number
    );

    // Narrow candidate programs via bigram intersection when query length >= 2
    let candidateIds: Iterable<string>;
    if (normQuery.length >= 2) {
      const grams = bigramsOf(normQuery);
      let smallestSet: Set<string> | null = null;
      for (const g of grams) {
        const bucket = this.bigramToProgramIds.get(g);
        if (!bucket || bucket.size === 0) {
          smallestSet = new Set();
          break;
        }
        if (smallestSet === null || bucket.size < smallestSet.size) {
          smallestSet = bucket;
        }
      }
      candidateIds = smallestSet ?? [];
    } else {
      candidateIds = this.programsById.keys();
    }

    const programHits: EpgProgramHit[] = [];
    for (const id of candidateIds) {
      const rec = this.programsById.get(id);
      if (!rec) continue;
      let score = 0;
      if (rec.normTitle === normQuery) {
        score = 100;
      } else if (rec.normTitle.startsWith(normQuery)) {
        score = 85;
      } else if (rec.normTitle.includes(normQuery)) {
        score = 65;
      } else if (rec.normSubtitle.includes(normQuery)) {
        score = 45;
      } else if (rec.normChannelTitle.includes(normQuery)) {
        score = 30;
      } else if (
        queryTokens.length > 1 &&
        queryTokens.every(
          (tok) =>
            rec.normTitle.includes(tok) ||
            rec.normSubtitle.includes(tok) ||
            rec.normChannelTitle.includes(tok)
        )
      ) {
        score = 40;
      }

      if (score > 0) {
        programHits.push({
          kind: 'program',
          program: rec.program,
          channel: this.getChannel(rec.program.channelId),
          score,
        });
      }
    }

    programHits.sort(
      (a, b) => b.score - a.score || b.program.startMs - a.program.startMs
    );

    const channels = channelHits.slice(0, limit).map((h) => h.channel);
    const remainingLimit = Math.max(0, limit - channels.length);
    const programs = programHits
      .slice(0, Math.max(limit, remainingLimit))
      .map((h) => ({ program: h.program, channel: h.channel }));

    const durationMs = Math.max(0, Number((nowPerfMs() - t0).toFixed(2)));
    this.lastSearchMs = durationMs;

    return {
      query,
      channels,
      programs,
      totalCount: channelHits.length + programHits.length,
      durationMs,
    };
  }

  getStats(): EpgStoreStats {
    return {
      channelCount: this.channelsById.size,
      programCount: this.programsById.size,
      indexedDbAvailable: this.isIndexedDbAvailable(),
      hydratedFromDb: this.hydratedFromDb,
      lastSearchMs: this.lastSearchMs,
    };
  }

  async clear(): Promise<void> {
    this.channelsById.clear();
    this.programsById.clear();
    this.programsByChannel.clear();
    this.bigramToProgramIds.clear();
    this.lastSearchMs = null;

    const db = await this.openDb();
    if (!db) return;
    await Promise.all([
      this.clearStore(db, CHANNELS_STORE),
      this.clearStore(db, PROGRAMS_STORE),
    ]);
  }

  private indexChannels(channels: readonly ChannelSummary[]): void {
    for (const ch of channels) {
      const normTitle = normalizeSearchText(ch.title);
      this.channelsById.set(ch.id, {
        channel: ch,
        normTitle,
        numberStr: String(ch.number),
        tokens: tokenize(normTitle),
      });
      const progIds = this.programsByChannel.get(ch.id);
      if (progIds && progIds.size > 0) {
        for (const pid of progIds) {
          const rec = this.programsById.get(pid);
          if (rec && rec.normChannelTitle !== normTitle) {
            this.removeProgramFromBigrams(pid, rec);
            rec.normChannelTitle = normTitle;
            this.addProgramToBigrams(pid, rec);
          }
        }
      }
    }
  }

  private indexPrograms(programs: readonly EpgProgram[]): void {
    for (const prog of programs) {
      const existing = this.programsById.get(prog.id);
      if (existing) {
        this.removeProgramFromBigrams(prog.id, existing);
      }

      const normTitle = normalizeSearchText(prog.title);
      const normSubtitle = normalizeSearchText(prog.subtitle ?? '');
      const ch = this.channelsById.get(prog.channelId);
      const normChannelTitle = ch?.normTitle ?? '';

      const rec: IndexedProgramRecord = {
        program: prog,
        normTitle,
        normSubtitle,
        normChannelTitle,
        tokens: tokenize(`${normTitle} ${normSubtitle}`),
      };
      this.programsById.set(prog.id, rec);

      let chSet = this.programsByChannel.get(prog.channelId);
      if (!chSet) {
        chSet = new Set<string>();
        this.programsByChannel.set(prog.channelId, chSet);
      }
      chSet.add(prog.id);

      this.addProgramToBigrams(prog.id, rec);
    }
  }

  private addProgramToBigrams(id: string, rec: IndexedProgramRecord): void {
    const combined = `${rec.normTitle} ${rec.normSubtitle} ${rec.normChannelTitle}`.trim();
    const grams = new Set(bigramsOf(combined));
    for (const g of grams) {
      let bucket = this.bigramToProgramIds.get(g);
      if (!bucket) {
        bucket = new Set<string>();
        this.bigramToProgramIds.set(g, bucket);
      }
      bucket.add(id);
    }
  }

  private removeProgramFromBigrams(id: string, rec: IndexedProgramRecord): void {
    const combined = `${rec.normTitle} ${rec.normSubtitle} ${rec.normChannelTitle}`.trim();
    const grams = new Set(bigramsOf(combined));
    for (const g of grams) {
      this.bigramToProgramIds.get(g)?.delete(id);
    }
  }

  private openDb(): Promise<IDBDatabase | null> {
    if (!this.isIndexedDbAvailable()) {
      return Promise.resolve(null);
    }
    if (this.dbPromise) {
      return this.dbPromise;
    }

    this.dbPromise = new Promise<IDBDatabase | null>((resolve) => {
      try {
        const req = indexedDB.open(EPG_DB_NAME, EPG_DB_VERSION);
        req.onupgradeneeded = () => {
          const db = req.result;
          if (!db.objectStoreNames.contains(CHANNELS_STORE)) {
            db.createObjectStore(CHANNELS_STORE, { keyPath: 'id' });
          }
          if (!db.objectStoreNames.contains(PROGRAMS_STORE)) {
            const store = db.createObjectStore(PROGRAMS_STORE, { keyPath: 'id' });
            store.createIndex('channelId', 'channelId', { unique: false });
          }
        };
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => resolve(null);
      } catch {
        resolve(null);
      }
    });

    return this.dbPromise;
  }

  private readAllFromStore<T>(db: IDBDatabase, storeName: string): Promise<T[]> {
    return new Promise((resolve) => {
      try {
        const tx = db.transaction(storeName, 'readonly');
        const store = tx.objectStore(storeName);
        const req = store.getAll();
        req.onsuccess = () => resolve(Array.isArray(req.result) ? (req.result as T[]) : []);
        req.onerror = () => resolve([]);
      } catch {
        resolve([]);
      }
    });
  }

  private async persistRecords<T>(
    storeName: string,
    records: readonly T[]
  ): Promise<void> {
    if (records.length === 0) return;
    const db = await this.openDb();
    if (!db) return;

    await new Promise<void>((resolve) => {
      try {
        const tx = db.transaction(storeName, 'readwrite');
        const store = tx.objectStore(storeName);
        for (const rec of records) {
          store.put(rec);
        }
        tx.oncomplete = () => resolve();
        tx.onerror = () => resolve();
      } catch {
        resolve();
      }
    });
  }

  private async deleteRecords(
    storeName: string,
    keys: readonly string[]
  ): Promise<void> {
    if (keys.length === 0) return;
    const db = await this.openDb();
    if (!db) return;

    await new Promise<void>((resolve) => {
      try {
        const tx = db.transaction(storeName, 'readwrite');
        const store = tx.objectStore(storeName);
        for (const key of keys) {
          store.delete(key);
        }
        tx.oncomplete = () => resolve();
        tx.onerror = () => resolve();
      } catch {
        resolve();
      }
    });
  }

  private clearStore(db: IDBDatabase, storeName: string): Promise<void> {
    return new Promise((resolve) => {
      try {
        const tx = db.transaction(storeName, 'readwrite');
        const store = tx.objectStore(storeName);
        store.clear();
        tx.oncomplete = () => resolve();
        tx.onerror = () => resolve();
      } catch {
        resolve();
      }
    });
  }
}
