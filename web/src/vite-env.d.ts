/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** Token printed by a debug `oly-server` (also in `<data dir>/server-token`); dev only. */
  readonly VITE_OLY_SERVER_TOKEN?: string;
  readonly VITE_MOCK_CORE?: string;
  readonly VITE_IPC_BENCH?: string;
}
