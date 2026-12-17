import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { apply, getPrefs } from "./lib/prefs";
import "./index.css";

const root = document.getElementById("root");
if (!root) throw new Error("#root not found");

apply();
// Reopen where the user left off, including the open chat (design §4.2).
if (!location.hash) history.replaceState(null, "", `#${getPrefs().lastRoute}`);

createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
