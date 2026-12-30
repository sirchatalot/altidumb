// The language comes first, because everything else has texts in it from the moment it is loaded.

import { loadLanguage, wantedLanguage } from "./language.ts";

try {
  await loadLanguage(wantedLanguage(localStorage, navigator.languages));
} finally {
  // Rather in English than not at all.
  await import("./start");
}
