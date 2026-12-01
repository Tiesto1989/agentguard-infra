# AgentGuard — Lizenzmodell

## Grundprinzip: offline, ohne Lizenzserver
- Lizenzen sind **offline gültige, Ed25519-signierte JSON-Dateien** (`license.json`).
- Der Vendor-**Public-Key** ist in den Client eingebettet (öffentlich by design). Der Private-Key liegt ausschließlich auf der Vendor-Maschine (`keys/license.key`) und wird nie ausgeliefert.
- **Es gibt keinen Lizenzserver** — weder lokal noch auf dem VPS. Der Updater auf dem VPS liefert nur signierte Update-Artefakte, keine Lizenzprüfungen.
- Keine Telefonie, keine Accounts, keine Aktivierungs-Netzwerke.

## Tier-Matrix
| Tier | Preis | Freischaltung |
|---|---|---|
| Starter | 19 EUR | CLI, Hardware-Scan, Linux-Diagnose, Provider-Discovery, JSON-Report |
| Basic | 39 EUR | + Reports mit Handlungsempfehlungen, History |
| Advanced | 79 EUR | + Benchmark-Engine, VRAM-Kalkulator |
| Pro | 129 EUR | + Optimizer, Transaktions-Engine mit Auto-Rollback, Regel-Engine |
| Complete | 199 EUR | + Cloud-Adapter, Updater-Client, alle Features |

## Upgrade-Rabatt (nativ, ohne Gutschein-Produkt)
Gumroad erkennt Bestandskäufe automatisch: Discount-Codes können auf **"Limit to existing customers"** beschränkt werden (Gumroad Help Artikel 128, verifiziert am 01.12.2026).
- Pro Stufe existiert ein Code fester Höhe = Preis der bereits gekauften Stufe: `UPGRADESTARTER` (19 EUR), `UPGRADEBASIC` (39 EUR), `UPGRADEADVANCED` (79 EUR), `UPGRADEPRO` (129 EUR).
- Der Code gilt für alle höheren Stufen; Gumroad prüft beim Checkout, ob der Käufer die Required-Stufe bereits besitzt (Konto oder Checkout-E-Mail, Guest-Käufe zählen bei bestätigter E-Mail).
- Ergebnis: Upgrades kosten automatisch nur die Differenz (z. B. Basic → Advanced = 40 EUR). Kein manuelles Gutschein-Handling.
- Wichtig: **"Automatically apply discount code" nicht verwenden** — das würde den Rabatt allen Kunden geben. Der Code wird über Produktlinks geteilt: `https://bjoernix77.gumroad.com/l/<slug>/UPGRADESTARTER`. Codes stapeln nicht (max. 1 pro Produkt).
- Lizenzseitig: Der Upgrade-Käufer erhält das Paket des höheren Tiers mit vorinstallierter, neu signierter `license.json` des höheren Tiers. Der alte Key wird nicht entwertet; die höhere Lizenz überschreibt beim Import (`agentguard license --key <file>`). Upgrade-Keys sind an keine Hardware gebunden.
- Status: Feature durch Gumroad-Doku belegt; End-to-End-Upgrade nicht getestet (erfordert echten Kauf).

## Verifizierte Evidenz
- Starter-Paket: `./agentguard license --key x` → `license valid: tier starter, features: [...]`; Benchmark-Versuch → `feature 'benchmark_engine' requires an Advanced license` (real getestet mit dem ausgelieferten Binary).
- Advanced-Paket: Benchmark läuft, gemessene Werte (TTFT 4042 ms, Prefill 126.7 tok/s, Decode 28.2 tok/s, VRAM 9513 MB — Strata qwen3.8-flash-next-q2_0).
- 34 Lizenz-/Update-Tests grün, darunter: manipulierte Lizenz → abgelehnt; falscher Tier → abgelehnt; abgelaufene Lizenz → abgelehnt; Downgrade im Manifest → abgelehnt.
