# Changelog

## 1.2.1 — 2026-12-09

### Features
- **KV-Tradeoff als Nutzerentscheidung** (`--allow-kv-tradeoff` / Server `allow_kv_tradeoff`):
  quantisierte KV-Varianten (q4_0/int8v4) werden nur noch bei gemessenem Decode-Gewinn
  übernommen — ohne Flag bleiben sie per Advisory mit Zahlen sichtbar (Entscheidung Björn 09.12.:
  „KV-Senkung ohne Begründung ist keine Verbesserung")
- **Dichte Kontextleiter** (8k–512k in ≤2×-Schritten): `--max-context` findet den Sweet-Spot
  statt grober Sprünge; Sweep-Varianten fast/standard/full
- **Kontext-Decken-Advisory**: meldet, wenn das Fenster die Modell-Decke erreicht (native 1M),
  inkl. KV-RAM-Hinweis
- **Prefill-bewusste Übernahme-Logik**: 5-%-Noise-Floor für Decode + 10-%-Floor für
  Prefill-Gewinn bei ≥98 %-Decode-Parität

### Fixes
- CLI: `--require`/`--only` akzeptieren jetzt Parameterwerte mit führendem Bindestrich
  (`allow_hyphen_values`) — die dokumentierte `tune --only kv --require --max-context=…`-Syntax
  war vorher nie lauffähig
- Spec-Sync: `write_args` hält `qwen4_mtp_spec` konsistent zu `--spec`

### Live-Verifikation (Referenz-Hardware: 30 GiB RAM, RTX 3080 + 2060, Strata Qwen4-35B-A3B UD-IQ4_XS)
- KV-Sweep @128k: k8v4 = schnellste Variante (181,2 tok/s, −23 % KV-RAM vs int8)
- Kontextleiter: Sweet-Spot 196.608 (181,8 tok/s); 524.288 ohne OOM, alle Qualitäts-Gates ✓
- Live-Apply k8v4 @ 262.144 (09.12.): Follow-up 171,9 tok/s (+6,5 % vs int8-Baseline), Needle/Logik ✓
- **200k-Echtkontext-Test** (198.383-Token-Prompt):
  WRITE 72,8 s (2.742 tok/s kalt) · READ 7,9 s (Needle-Retrieval 3/3, Decode 139,8 tok/s,
  92 % Prefix-Cache-Treffer) · COMPRESS 11,8 s (198k → 119-Wörter-Zusammenfassung, Needles 3/3,
  Decode 149,6 tok/s, Spec-MTP-3-Akzeptanz 79–84 %)
- Tests: 121/121 ✓

## 1.2.0 — 2026-12-08
## 1.2.0 — 09.12.2026

### Neu
- **`--only`-Flag für `tune`:** sweebt nur die angegebenen Parameter (kommagetrennt, z. B. `--only spec,prefill`) — gezielter Mini-Sweep statt blindem Full-Run. Unbekannte Flags brechen ab, **bevor** irgendetwas geschrieben wird.

### Behoben
- **Spec-Placebo:** Der Strata-Control-Layer ignorierte `--spec` aus den Launch-Args und las stattdessen das Top-Level-Feld `qwen4_mtp_spec` (Default 3) aus dem Profil. `write_args` synchronisiert das Feld jetzt mit — Spec-Tuning hat erstmals echte Wirkung (vorher maßen alle Spec-Trials denselben Effektivwert).
- **Fake-Gewinne aus Messrauschen:** Adoptions-Schwelle 5 % (`ADOPTION_MIN_GAIN=0.05`) statt „jeder Cent besser". Mess-Protokoll: 1 Restart + 3 Benchmarks auf derselben Instanz, Aggregation per Median (0.0-Läufe gefiltert), Qualitäts-Gates (Needle/Logik) per Majority-Vote. B4-Retry entfernt (verstärke den Warm-up-Bias).
- **Verify-Defect:** `verify_and_rollback` erhält jetzt die echte Post-Apply-Messung (3 Läufe, Median) statt des Trial-Werts; Result-JSON und Transaktions-Note führen `post_apply_decode/post_apply_prefill`.

### Validiert (Live, 09.12.2026)
- Mini-Sweep `--only spec,prefill` (6 Trials; `spec=4`/`prefill=4096` als Identität zum Profil übersprungen): Baseline-Median **159.5 tok/s** Decode; bester Trial **159.6 tok/s** (+0.06 % — innerhalb der 5-%-Rauschbandbreite → korrekt verworfen). Kein Fake-Apply, Profil unverändert, 8 Service-Restarts, alle Quality-Gates grün.
- Workspace-Tests: **117 grün** (101 core + 14 cli + 2 integration), Clippy 32 Warnungen / 0 Errors.

### Bekannte Einschränkung
- Der Prefill-Benchmark misst bei wiederholten Läufen prefix-cache-warme Pfade (Absolutwerte ~470–650k tok/s sind Cache-Treffer, nicht echte Prefill-Rate). Innerhalb eines Laufs sind die Werte vergleichbar; echte Cache-Busting-Promptrotation ist für 1.3 geplant.

## 1.1.0 — 08.12.2026

- Webhook-basierte Lizenzierung (pro Kauf individualisierte `license.json` per E-Mail, keine gebündelten Lizenzen mehr).
- Prefill-Option A (Chunked-Prefill-Steuerung), KV-Trade-off-Regel (Sub-int8-KV nur messen, nie auto-applied), Strata-Takeover-Flow mit `--approve-restart`.

*Ältere Historie: `git log` auf `main`.*