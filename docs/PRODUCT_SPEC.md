# AgentGuard Infra — Produkt-Spezifikation (Verständnis-Validierung)

Status: VERSTANDEN, NICHT GEBAUT. Dient als Referenzrahmen. Offene Punkte = "OFFEN".

## Kernmethode: fixe Basis + parametrisches Tuning
- **Basis = bestehendes Setting** (z. B. 128k Kontext, Q4-KV). Diese Referenz wird IMMER gleich gehalten.
- Parameter **ergänzen oder entfernen**, die nachweislich besser sind.
- Diese Parameter **schrittweise in ihren Werten fein-tunen** (ein Parameter zur Zeit, jeweils nachmessen).
- Engines abgebildet: **Strata, llama.cpp, Ollama** (am meisten genutzt).

## Säule 1 — Ist-Analyse + Tuning-Loop (Web-UI, voll steuerbar)
Ablauf in realen, einzeln bestätigten Schritten:
1. **Erkennung**: laufende KI-Instanz + Engine (Strata / llama.cpp / Ollama) + Modell + aktives Profil erkennen.
2. **Konfig-Audit**: alle aktiven Parameter auslesen und anzeigen (was ist gesetzt, wie).
3. **Baseline-Messung**: Prefill tok/s, Decode tok/s, TTFT, Hardware-Auslastung (GPU/CPU/RAM/VRAM) — gemessen, nicht geschätzt.
4. **Referenz-Instanz**: alte Instanz pausieren, eigene Instanz mit identischer Basis (same Modell + same Engine) starten.
5. **Schrittweises Tuning**: Parameter einzeln ergänzen/entfernen/fein-tunen, jeweils nachmessen.
6. **Logik-Tests**: Needle-in-a-Haystack, Logik-/Reasoning-Tests, um Korrektheit neben Speed zu prüfen.
7. **Übernahme-Option**: nur wenn nachweislich besser → bestehende Config speichern (Backup), neue Config setzen, Dienst neu starten.

## Säule 2 — Vergleichstest (Modelle/Quantisierungen)
- Modelle + Quantisierungen aus HuggingFace abrufen.
- Für die erkannte Hardware optimale Settings wählen.
- Dieselbe Testreihe (Prefill/Decode/TTFT + Needle/Logik).

## Säule 3 — Empfehlung bei leerem System
- Hardware erkennen (GPU, VRAM, RAM, CPU).
- KI-Modell + Software vorschlagen, wenn nichts installiert ist.

## Kritische Annahmen / Risiken (OFFEN)
- **"100% aller Parameter aller KI-Softwares bekannt"**: realistisch NICHT als Vorwissen, sondern als **verifizierte Parameter-Registry pro Engine**, die aus der Engine selbst (CLI --help, Docs, Config) abgeleitet und empirisch geprüft wird. Unbekannte Parameter = "nicht getuned".
- **Selbst-Pause-Paradox**: Tuning der eigenen Backend-Instanz (Strata) ist nur sicher, weil der Agent während des Tool-Calls blockiert ist und die Instanz danach wiederhergestellt wird. In der Web-UI als Hintergrund-Job mit garantierter Restore.
- **Same-Model-Referenz**: nur stabil, wenn Referenz = dasselbe Modell + dieselbe Engine (Strata-Format ist nicht vanilla-ladbar, 66 GB passt nicht in 10 GB VRAM). Fremdmodell = nur Hardware-Probe.
- **OpenRouter (free) = temporäres Gehirn für HERMES, NICHT fürs Tool**: Während Strata für Baseline/Tuning pausiert, schaltet Hermes seine Reasoning-Last auf ein OpenRouter-Free-Modell um, damit die Sitzung weiterläuft. Die Tool-Logik ruft OpenRouter selbst NICHT auf. Needle-/Logik-Tests laufen gegen die lokale Instanz. Die Auswahl des Free-Modells ist eine Hermes-/Gateway-Konfiguration, kein Tool-Feature.

## Verifikation
- Jeder "besser"-Claim braucht gemessene Zahlen (Prefill/Decode/TTFT) + Logiktest-Bestehen.
- Übernahme nur mit Backup der alten Config + Rollback-Möglichkeit.
