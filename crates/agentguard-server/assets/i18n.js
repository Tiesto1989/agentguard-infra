// AgentGuard i18n: Deutsch/Englisch-Umschaltung mit Tooltips.
// Sprache wird in localStorage persistiert; alle statischen Labels, Hinweise und
// Fußzeilen werden übersetzt, die Navigationslinks erhalten erklärende Tooltips.
(function () {
  const NAV = {
    '/': 'nav_overview',
    '/infra': 'nav_infra',
    '/providers': 'nav_providers',
    '/models': 'nav_models',
    '/benchmarks': 'nav_benchmarks',
    '/optimize': 'nav_optimize',
    '/monitor': 'nav_monitor',
    '/backup': 'nav_backup',
    '/security': 'nav_security',
    '/license': 'nav_license',
    '/updates': 'nav_updates',
    '/settings': 'nav_settings',
    '/kanban': 'nav_kanban',
    '/release': 'nav_release'
  };

  const T = {
    nav_overview: ['Übersicht', 'Overview'],
    nav_infra: ['Infrastruktur', 'Infrastructure'],
    nav_providers: ['Provider', 'Providers'],
    nav_models: ['Modelle', 'Models'],
    nav_benchmarks: ['Benchmarks', 'Benchmarks'],
    nav_optimize: ['Optimierung', 'Optimize'],
    nav_monitor: ['Monitor', 'Monitor'],
    nav_backup: ['Sicherung', 'Backup'],
    nav_security: ['Sicherheit', 'Security'],
    nav_license: ['Lizenz', 'License'],
    nav_updates: ['Updates', 'Updates'],
    nav_settings: ['Einstellungen', 'Settings'],
    nav_kanban: ['Kanban', 'Kanban'],
    nav_release: ['Release', 'Release'],
    h1_overview: ['Übersicht', 'Overview'],
    h1_infra: ['Infrastruktur (Read-only-Scan)', 'Infrastructure (read-only scan)'],
    h1_providers: ['Provider', 'Providers'],
    h1_models: ['Modell-Kalkulator (theoretisch)', 'Model calculator (theoretical)'],
    h1_benchmarks: ['Benchmarks (gemessen)', 'Benchmarks (measured)'],
    h1_optimize: ['Optimierung', 'Optimization'],
    h1_monitor: ['Dauerüberwachung', 'Continuous monitoring'],
    h1_backup: ['Sicherung & Wiederherstellung', 'Backup & recovery'],
    h1_security: ['Security-Audit', 'Security audit'],
    h1_license: ['Lizenz', 'License'],
    h1_updates: ['Updates', 'Updates'],
    h1_settings: ['Einstellungen', 'Settings'],
    h1_kanban: ['Kanban — Meilenstein-Fortschritt', 'Kanban — milestone progress'],

    tip_nav_overview: ['Live-Systemübersicht: Hardware, Provider und Modelle auf einen Blick.', 'Live system overview: hardware, providers and models at a glance.'],
    tip_nav_infra: ['Read-only-Hardware-Scan: CPU, RAM, GPUs und Disks.', 'Read-only hardware scan: CPU, RAM, GPUs and disks.'],
    tip_nav_providers: ['Erkannte Inferenz-Provider: Strata, llama.cpp, Ollama, vLLM und Cloud-APIs.', 'Detected inference providers: Strata, llama.cpp, Ollama, vLLM and cloud APIs.'],
    tip_nav_models: ['VRAM-Kalkulator: theoretische Kalkulation gegenüber gemessenen Werten.', 'VRAM calculator: theoretical estimate versus measured values.'],
    tip_nav_benchmarks: ['Benchmark-Engine: TTFT, Prefill- und Decode-Geschwindigkeit, real gemessen.', 'Benchmark engine: TTFT, prefill and decode speed, measured for real.'],
    tip_nav_optimize: ['Optimierung mit Transaktions-Engine: jede Änderung mit Auto-Rollback.', 'Optimization with transaction engine: every change with auto-rollback.'],
    tip_nav_monitor: ['Health-, Speicher-, Temperatur- und Kosten-Checks (read-only).', 'Health, memory, temperature and cost checks (read-only).'],
    tip_nav_backup: ['Snapshots und Wiederherstellung der Konfiguration.', 'Snapshots and configuration restore.'],
    tip_nav_security: ['Security-Audit: Secrets, Ports und Berechtigungen, ohne Änderungen.', 'Security audit: secrets, ports and permissions, without changes.'],
    tip_nav_license: ['Offline-Lizenzen (Ed25519), Produktstufen und Upgrade-Optionen.', 'Offline licenses (Ed25519), product tiers and upgrade options.'],
    tip_nav_updates: ['Signierte Updates über das verschlüsselte IP-Endpoint.', 'Signed updates via the encrypted IP endpoint.'],
    tip_nav_settings: ['Konfiguration: Host, Port, Lizenz und Sprache.', 'Configuration: host, port, license and language.'],
    tip_nav_kanban: ['Projekt-Kanban-Board als Live-Ansicht (read-only).', 'Project kanban board as a live view (read-only).'],
    tip_nav_release: ['Release-Vorschau mit Produktstufen und Artefakten.', 'Release preview with product tiers and artifacts.'],

    index_footer: ['AgentGuard — alle Werte live gemessen, keine Schätzungen.', 'AgentGuard — all values measured live, no estimates.'],
    infra_footer: ['Quelle: /proc, /sys, nvidia-smi (read-only). Scan-Zeitpunkt wird mitgeliefert.', 'Source: /proc, /sys, nvidia-smi (read-only). Scan timestamp included.'],
    providers_footer: ['Discovery: Binary + Port + HTTP-Probe, live auf diesem Host.', 'Discovery: binary + port + HTTP probe, live on this host.'],
    benchmarks_footer: ['Alle Werte gemessen, in der SQLite-Historie persistiert.', 'All values measured and persisted in the SQLite history.'],
    benchmarks_run: ['Benchmark ausführen', 'Run benchmark'],
    optimize_hint: ['Automatische Änderungen sind standardmäßig gesperrt — jede Empfehlung braucht explizite Freigabe.', 'Automatic changes are disabled by default — every recommendation requires explicit approval.'],
    optimize_footer: ['Empfehlungen regelbasiert aus gemessenen Hardware- und Benchmark-Daten. Theoretische Effekte sind als theoretisch gekennzeichnet.', 'Recommendations are rule-based on measured hardware and benchmark data. Theoretical effects are marked as theoretical.'],
    monitor_hint: ['Regel-Engine: Health-, Speicher-, Temperatur- und Kosten-Checks — alle read-only.', 'Rule engine: health, memory, temperature and cost checks — all read-only.'],
    monitor_alerts: ['Warnungen', 'Alerts'],
    monitor_health: ['Provider-Gesundheit', 'Provider health'],
    monitor_footer: ['Letzter Regel-Check live bei Seitenaufruf. Budget-Check: Standard 100 € pro Monat (konfigurierbar).', 'Last rule check runs live on page load. Budget check: default 100 € per month (configurable).'],
    backup_hint: ['Transaktionsablauf: Pre-Snapshot → Vorher-Messung → Änderung → Nachher-Messung → Auto-Rollback bei Regression.', 'Transaction flow: pre-snapshot → before measurement → change → after measurement → automatic rollback on regression.'],
    backup_demo: ['Rollback-Demo ausführen', 'Run rollback demo'],
    backup_log: ['Transaktionsprotokoll', 'Transaction log'],
    backup_footer: ['Snapshots: SHA-256-verifiziert, Restore mit einem Befehl.', 'Snapshots: SHA-256 verified, restore with one command.'],
    security_hint: ['Read-only-Selbstprüfung des AgentGuard-Systems. Keine Änderungen, keine Secrets.', 'Read-only self-check of the AgentGuard system. No changes, no secrets.'],
    security_checks: ['Prüfungen', 'Checks'],
    security_footer: ['Secret-Maskierung: alle Reports werden vor Ausgabe bereinigt (sk-, AIza, Bearer, ey-JWT).', 'Secret masking: all reports are scrubbed before output (sk-, AIza, Bearer, ey-JWT).'],
    license_hint: ['Offline-Lizenzschlüssel (Ed25519), keine Telemetrie, kein Lizenzserver. Produktstufen und Feature-Matrix:', 'Offline license keys (Ed25519), no telemetry, no license server. Product tiers and feature matrix:'],
    license_tiers: ['Produktstufen', 'Product tiers'],
    license_status: ['Status', 'Status'],
    license_th_tier: ['Stufe', 'Tier'],
    license_th_price: ['Preis', 'Price'],
    license_th_devices: ['Geräte', 'Devices'],
    license_th_features: ['Features', 'Features'],
    license_none: ['Keine aktive Lizenz — Starter-Features frei.', 'No active license — Starter features free.'],
    license_active: ['Lizenz aktiv', 'License active'],
    license_expires: ['läuft ab', 'expires'],
    license_featcount: ['Features', 'features'],
    models_footer: ['Kalkulator: Gewichte + KV-Cache (FP16) + Aktivierungen + 512 MB Runtime-Overhead.', 'Calculator: weights + KV cache (FP16) + activations + 512 MB runtime overhead.'],
    models_calc: ['Berechnen', 'Calculate'],
    updates_hint: ['Signierte Manifeste (Ed25519) plus SHA-256-Artefakt-Hashes. Downgrade-Schutz aktiv. Kanäle: stable, beta.', 'Signed manifests (Ed25519) plus SHA-256 artifact hashes. Downgrade protection active. Channels: stable, beta.'],
    updates_manifest: ['Manifest (stable)', 'Manifest (stable)'],
    settings_config: ['Effektive Konfiguration', 'Effective configuration'],
    kanban_footer: ['Quelle: kanban/board.json — einzige Wahrheit, read-only Ansicht.', 'Source: kanban/board.json — single source of truth, read-only view.'],
    release_headline: ['Local-first Analyse, Benchmark und sichere Optimierung von KI-Infrastrukturen', 'Local-first analysis, benchmarking and safe optimization of AI infrastructures'],
    release_preview_note: ['Release-Vorschau für den Gumroad-Start. Alle Screenshots stammen aus der tatsächlich laufenden Anwendung.', 'Release preview for the Gumroad launch. All screenshots come from the actually running application.'],
    release_tiers: ['Produktstufen', 'Product tiers'],
    release_th_tier: ['Stufe', 'Tier'],
    release_th_price: ['Preis', 'Price'],
    release_th_devices: ['Geräte', 'Devices'],
    release_th_features: ['Kern-Features', 'Core features'],
    release_artifacts: ['Artefakte und Prüfsummen', 'Artifacts and checksums'],
    release_licenses: ['Lizenzmodell', 'License model'],
    release_offline: ['Lizenzen offline gültig (Ed25519-signiert), kein Lizenzserver, keine Telemetrie.', 'Licenses valid offline (Ed25519-signed), no license server, no telemetry.'],
    release_screenshots: ['Live-Screenshots', 'Live screenshots'],
    release_artifacts: ['Release-Artefakte', 'Release artifacts'],
    release_license_note: ['jeweils mit vorinstallierter, signierter Lizenz', 'each with a pre-installed, signed license'],
    release_e2e: ['E2E verifiziert: Tamper-Test (Signatur), Corrupted-Artifact-Test (Hash), Downgrade-Schutz, Rollback — 6/6 PASS. Cleanroom-Test im Ubuntu-24.04-Container: .deb-Installation und CLI-Scan funktionierten.', 'E2E verified: tamper test (signature), corrupted artifact test (hash), downgrade protection, rollback — 6/6 PASS. Cleanroom test in an Ubuntu 24.04 container: .deb installation and CLI scan worked.'],
    tier_starter: ['CLI, Hardware-Inventar, Linux-Diagnose, Basis-Discovery, JSON-Report', 'CLI, hardware inventory, Linux diagnosis, basic discovery, JSON report'],
    tier_basic: ['+ Web-UI, Provider-Adapter, Modell-Kalkulator, Empfehlungen, Health-Checks', '+ web UI, provider adapters, model calculator, recommendations, health checks'],
    tier_advanced: ['+ Benchmark-Engine, Cloud-Vergleich, Kostenanalyse, Regel-Engine', '+ benchmark engine, cloud comparison, cost analysis, rule engine'],
    tier_pro: ['+ Auto-Optimierung mit Rollback, Monitoring, Security-Audit, Auto-Updates, API', '+ automatic optimization with rollback, monitoring, security audit, auto-updates, API'],
    tier_complete: ['+ Multi-System, Profile, erweiterte Reports', '+ multi-system, profiles, advanced reports']
  };

  let lang = 'de';
  try { lang = localStorage.getItem('ag_lang') || 'de'; } catch (e) {}

  function t(key) {
    const v = T[key];
    return v ? v[lang === 'de' ? 0 : 1] : null;
  }
  window.agT = t;
  window.agLang = function () { return lang; };

  function apply() {
    document.documentElement.lang = lang;
    document.querySelectorAll('nav a').forEach(function (a) {
      const key = NAV[a.getAttribute('href')];
      if (key) {
        a.textContent = t(key) || a.textContent;
        a.title = t('tip_' + key) || '';
      }
    });
    document.querySelectorAll('[data-i18n]').forEach(function (el) {
      const v = t(el.getAttribute('data-i18n'));
      if (v) el.textContent = v;
    });
    document.querySelectorAll('[data-i18n-tip]').forEach(function (el) {
      const v = t(el.getAttribute('data-i18n-tip'));
      if (v) el.title = v;
    });
    document.querySelectorAll('.lang-toggle button').forEach(function (b) {
      b.classList.toggle('on', b.getAttribute('data-lang') === lang);
    });
    if (window.agLangChanged) window.agLangChanged(lang);
  }

  const header = document.querySelector('header');
  if (header) {
    const div = document.createElement('div');
    div.className = 'lang-toggle';
    div.innerHTML = '<button data-lang="de" title="Deutsch">DE</button><button data-lang="en" title="English">EN</button>';
    header.appendChild(div);
    div.querySelectorAll('button').forEach(function (b) {
      b.addEventListener('click', function () {
        lang = b.getAttribute('data-lang');
        try { localStorage.setItem('ag_lang', lang); } catch (e) {}
        apply();
      });
    });
  }
  apply();
})();
