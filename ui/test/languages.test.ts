import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { languages, texts, untranslated } from "../../scripts/texts.mjs";
import { FORMS, languageNeedsRestart, LANGUAGES, menuLabel, plural, speak, systemLanguage, t, told, wantedLanguage, type Language, type Texts } from "../src/language.ts";

const wanted: Map<string, string> = texts();
const all: Map<Language, Texts> = languages();
afterEach(() => speak("en", {}));

const holes = (text: string) => [...text.matchAll(/\{\w+\}/g)].map(([hole]) => hole).sort();

test("each language has all texts, and no others", () => {
  assert.ok(wanted.size > 1900, String(wanted.size));
  assert.deepEqual([...all.keys()].sort(), LANGUAGES.map(([code]) => code).filter((code) => code !== "en").sort());
  for (const [code, own] of all) {
    const missing = [...wanted.keys()].filter((text) => !own[text]);
    const extra = Object.keys(own).filter((text) => !wanted.has(text));
    assert.deepEqual({ missing, extra }, { missing: [], extra: [] }, `${code}: see node scripts/texts.mjs`);
  }
});

test("translations have the same things to fill in", () => {
  for (const [code, own] of all) {
    for (const [english, text] of Object.entries(own)) {
      const forms = text.split("|");
      if (!english.includes("|")) {
        assert.deepEqual(holes(text), holes(english), `${code}: ${english}`);
        continue;
      }
      assert.equal(forms.length, FORMS[code].length, `${code}: ${english}`);
      const known = holes(english);
      for (const form of forms) assert.ok(holes(form).every((hole) => known.includes(hole)), `${code}: ${form}`);
    }
  }
});

test("the source shows no text without asking for its translation", () => {
  assert.deepEqual(untranslated(), []);
});

test("texts are filled in, and stay English without a translation", () => {
  assert.equal(t("Save changes to {name}?", { name: "A {b} $1" }), "Save changes to A {b} $1?");
  speak("de", { "Save changes to {name}?": "Änderungen an {name} speichern?" });
  assert.equal(t("Save changes to {name}?", { name: "x" }), "Änderungen an x speichern?");
  assert.equal(t("Close"), "Close");
});

test("numbers choose the form of a word", () => {
  const count = (n: number) => plural(n, "{n} object", "{n} objects");
  assert.deepEqual([1, 2, 0].map(count), ["1 object", "2 objects", "0 objects"]);
  speak("uk", { "{n} object|{n} objects": "{n} об'єкт|{n} об'єкти|{n} об'єктів" });
  assert.deepEqual([1, 3, 5, 11, 21].map(count), ["1 об'єкт", "3 об'єкти", "5 об'єктів", "11 об'єктів", "21 об'єкт"]);
  speak("ja", { "{n} object|{n} objects": "{n} 個" });
  assert.deepEqual([1, 2].map(count), ["1 個", "2 個"]);
});

test("messages of the engine are found again after something was filled in", () => {
  speak("de", {
    "Clearance Constraint: ({sizes}) Between {what1} And {what2}": "Abstand: ({sizes}) zwischen {what1} und {what2}",
    "Pad {at} on {layer}": "Pad {at} auf {layer}",
    "Track {at} on {layer}": "Leiterbahn {at} auf {layer}",
    "{field} can't be changed": "{field} kann nicht geändert werden",
    Net: "Netz",
  });
  assert.equal(
    told("Clearance Constraint: (5mil < 8mil) Between Pad R1-1(1mil,2mil) on Top Layer And Track (0mil,0mil)(9mil,9mil) on Top Layer"),
    "Abstand: (5mil < 8mil) zwischen Pad R1-1(1mil,2mil) auf Top Layer und Leiterbahn (0mil,0mil)(9mil,9mil) auf Top Layer",
  );
  // Names aren't translated, whatever they are.
  assert.equal(told("Net can't be changed"), "Net kann nicht geändert werden");
  assert.equal(told("Something else"), "Something else");
});

test("menus keep the letters of Altium", () => {
  assert.equal(menuLabel("&Place"), "&Place");
  speak("de", { Place: "Platzieren", "Save As...": "Speichern unter...", Track: "Leiterbahn", Exit: "Straße" });
  assert.equal(menuLabel("&Place"), "&Platzieren");
  assert.equal(menuLabel("Save &As..."), "Speichern unter... (&A)".replace("... (&A)", " (&A)..."));
  assert.equal(menuLabel("&Track"), "Lei&terbahn");
  assert.equal(menuLabel("&Exit"), "Straß&e");
  speak("ja", { Place: "配置" });
  assert.equal(menuLabel("&Place"), "配置 (&P)");
});

test("the language is the one that was chosen, or that of the system", () => {
  assert.equal(systemLanguage(["fr-CA", "en"]), "fr");
  assert.equal(systemLanguage(["zh-Hans-CN"]), "zh");
  assert.equal(systemLanguage(["nl", "de-CH"]), "de");
  assert.equal(systemLanguage(["nl"]), "en");
  const kept = (text: string | null) => ({ getItem: () => text });
  assert.equal(wantedLanguage(kept('{"language":"ko"}'), ["fr"]), "ko");
  assert.equal(wantedLanguage(kept('{"language":"xx"}'), ["fr"]), "fr");
  assert.equal(wantedLanguage(kept("damaged"), ["fr"]), "fr");
  assert.equal(wantedLanguage(kept(null), ["fr"]), "fr");
});

test("Australian English changes the app name but leaves designs and Altium alone", () => {
  assert.equal(systemLanguage(["en-au"]), "en-AU");
  assert.equal(systemLanguage(["en-GB", "en-AU"]), "en");
  assert.equal(wantedLanguage({ getItem: () => '{"language":"en-AU"}' }, ["fr"]), "en-AU");
  speak("en-AU", all.get("en-AU")!);
  assert.equal(t("Altidumb"), "Altidum");
  assert.equal(menuLabel("&About Altidumb"), "&About Altidum");
  assert.equal(t("Save changes to {name}?", { name: "Altidumb" }), "Save changes to Altidumb?");
  assert.match(told("Altidumb can't open this kind of file"), /Altidum /);
  assert.match(t("Idle state - ready for command"), /mate/);
  assert.match(t("An open source schematic and PCB editor for Altium Designer files."), /Altium Designer/);
  for (const key of wanted.keys()) {
    if (key.includes("Altidumb")) assert.doesNotMatch(t(key), /Altidumb/);
  }
});

test("Toki Pona is selectable and uses invariant plural forms", () => {
  assert.equal(systemLanguage(["tok", "en"]), "tok");
  assert.equal(wantedLanguage({ getItem: () => '{"language":"tok"}' }, ["en"]), "tok");
  speak("tok", all.get("tok")!);
  assert.ok(t("Preferences").length > 0 && t("Preferences") !== "Preferences");
  const one = plural(1, "{n} object selected", "{n} objects selected");
  const five = plural(5, "{n} object selected", "{n} objects selected");
  assert.notEqual(one, "1 object selected");
  assert.equal(one, five.replace("5", "1"));
  assert.ok(menuLabel("&Place").includes("&"));
});

test("changing language detects when a restart is required", () => {
  assert.equal(languageNeedsRestart("de", "en", ["en-US"]), true);
  assert.equal(languageNeedsRestart("en", "en", ["en-US"]), false);
  assert.equal(languageNeedsRestart("", "en", ["en-US"]), false);
  assert.equal(languageNeedsRestart("", "de", ["en-US"]), true);
  assert.equal(languageNeedsRestart("", "tok", ["nl"]), true);
  assert.equal(languageNeedsRestart("", "en", ["nl"]), false);
  assert.equal(languageNeedsRestart("en-AU", "en", ["en-AU"]), true);
  assert.equal(languageNeedsRestart("", "en-AU", ["en-AU"]), false);
});
