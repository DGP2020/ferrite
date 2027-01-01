//! Dashboard generator for terminal and standalone HTML reporting.

use crate::models::{AssuranceLevel, FunctionReport, LibraryConfig, VerdictKind};
use std::fmt::Write as _;
use std::path::Path;

pub struct Dashboard;

#[derive(Debug, Default)]
struct SummaryCounts {
    total: usize,
    total_execs: u64,
    l4: usize,
    l3: usize,
    l2: usize,
    l0_l1: usize,
    latent_bugs: usize,
    failed: usize,
    total_unsafe: u64,
    total_cost_usd: f64,
    total_latency_ms: u64,
    coverage_c_avg: f64,
    coverage_rust_avg: f64,
}

impl SummaryCounts {
    fn from_reports(reports: &[FunctionReport]) -> Self {
        let mut s = Self {
            total: reports.len(),
            ..Default::default()
        };

        let mut cov_c_sum = 0.0;
        let mut cov_r_sum = 0.0;
        let mut cov_c_count = 0usize;
        let mut cov_r_count = 0usize;

        for rep in reports {
            s.total_execs += rep.verdict.executions;
            s.total_unsafe += rep.unsafe_line_count as u64;
            s.total_cost_usd += rep.total_cost_usd;
            s.total_latency_ms += rep.total_latency_ms;
            if let Some(v) = rep.verdict.coverage_c_percent {
                cov_c_sum += v;
                cov_c_count += 1;
            }
            if let Some(v) = rep.verdict.coverage_rust_percent {
                cov_r_sum += v;
                cov_r_count += 1;
            }

            match rep.verdict.kind {
                VerdictKind::CLatentBug => s.latent_bugs += 1,
                VerdictKind::Diverged | VerdictKind::HarnessFailed | VerdictKind::CompileFailed => {
                    s.failed += 1
                }
                VerdictKind::Equivalent => match rep.verdict.assurance_level {
                    Some(AssuranceLevel::L4) => s.l4 += 1,
                    Some(AssuranceLevel::L3) => s.l3 += 1,
                    Some(AssuranceLevel::L2) => s.l2 += 1,
                    Some(AssuranceLevel::L1 | AssuranceLevel::L0) => s.l0_l1 += 1,
                    None => s.failed += 1,
                },
            }
        }

        if cov_c_count > 0 {
            s.coverage_c_avg = cov_c_sum / cov_c_count as f64;
        }
        if cov_r_count > 0 {
            s.coverage_rust_avg = cov_r_sum / cov_r_count as f64;
        }

        s
    }

    fn verified_total(&self) -> usize {
        self.l4 + self.l3 + self.l2
    }
}

impl Dashboard {
    /// Render clean, human-readable terminal dashboard.
    pub fn render_terminal(config: &LibraryConfig, reports: &[FunctionReport]) {
        let stats = SummaryCounts::from_reports(reports);
        let compile_ok = reports
            .iter()
            .filter(|r| r.verdict.kind != VerdictKind::CompileFailed)
            .count();

        println!();
        println!(
            "\x1b[38;2;255;138;31m================================================================================\x1b[0m"
        );
        println!(
            "\x1b[1m  FERRITE MIGRATION REPORT\x1b[0m  |  {} (v{})",
            config.library.name, config.version
        );
        println!(
            "\x1b[38;2;255;138;31m--------------------------------------------------------------------------------\x1b[0m"
        );
        println!(
            "  Units: {:<6}  Compiled: {}/{}  Executions: {}  Unsafe lines: {}",
            stats.total,
            compile_ok,
            stats.total,
            format_num(stats.total_execs),
            stats.total_unsafe
        );
        println!(
            "  Verified (L2-L4): {}  |  L4: {}  L3: {}  L2: {}  L0-L1: {}  |  Latent C bugs: {}  Failed: {}",
            stats.verified_total(),
            stats.l4,
            stats.l3,
            stats.l2,
            stats.l0_l1,
            stats.latent_bugs,
            stats.failed
        );
        println!(
            "\x1b[38;2;255;138;31m================================================================================\x1b[0m"
        );
        println!();

        for rep in reports {
            let (ansi, label) = verdict_presentation(rep);
            let color = match ansi {
                "verified" => "\x1b[36m",
                "latent" => "\x1b[33m",
                "compiled" => "\x1b[33m",
                _ => "\x1b[31m",
            };

            let c_cov = format_coverage(rep.verdict.coverage_c_percent);
            let r_cov = format_coverage(rep.verdict.coverage_rust_percent);
            let safety_note = if rep.unsafe_line_count == 0 {
                "100% Safe Rust"
            } else {
                "CONTAINS UNSAFE"
            };

            println!("* {}  {}[ {} ]\x1b[0m", rep.unit.name, color, label);
            println!("  C signature : {}", rep.unit.signature);
            println!("  Rust target : {}", rep.unit.rust_contract_sig);
            println!("  Source      : {}", rep.unit.source_ref);
            println!(
                "  Executions  : {} differential runs  |  Coverage C {} / Rust {} (plateau: {})",
                format_num(rep.verdict.executions),
                c_cov,
                r_cov,
                rep.verdict.coverage_plateaued
            );
            println!(
                "  Unsafe lines: {} ({})  |  Attempts: {}  |  Notes: {}",
                rep.unsafe_line_count, safety_note, rep.attempt_count, rep.verdict.notes
            );
            println!(
                "\x1b[2m--------------------------------------------------------------------------------\x1b[0m"
            );
        }
    }

    /// Build the standalone HTML dashboard document as a String.
    ///
    /// Uses a KAIROS-inspired obsidian/paper/amber design system with Space Grotesk
    /// typography (Space Mono strictly inside `<code>` / `<pre>`), zero external
    /// JS dependencies, native `<details>` inspection, and ~1.4 KB of progressive
    /// vanilla JS for live filtering, copy buttons, and scroll-reveal polish.
    pub fn render_html(config: &LibraryConfig, reports: &[FunctionReport]) -> String {
        let stats = SummaryCounts::from_reports(reports);
        let safe_lib_name = html_escape(&config.library.name);
        let verified_count = stats.verified_total();
        let compile_ok = reports
            .iter()
            .filter(|r| r.verdict.kind != VerdictKind::CompileFailed)
            .count();

        let statement_html = build_summary_statement(&stats, compile_ok, &safe_lib_name);
        let ladder_html = build_assurance_ladder(&stats);
        let rows_html = build_ledger_rows(reports);

        let count_verified = verified_count;
        let count_latent = stats.latent_bugs;
        let count_compiled = stats.l0_l1;
        let count_failed = stats.failed;

        format!(
            r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<meta name="theme-color" content="#07070A">
<meta name="description" content="Ferrite verified C-to-Rust migration report for {lib_name}.">
<title>Ferrite · {lib_name}</title>
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=Space+Grotesk:wght@400;500;700&family=Space+Mono:wght@400;700&display=swap" rel="stylesheet">
<script>document.documentElement.classList.add('js');</script>
<style>
:root {{
  color-scheme: dark;
  --void: #07070A;
  --midnight: #101018;
  --charcoal: #191924;
  --surface-hi: #222230;
  --paper: #F0EEEA;
  --paper-dim: #A8A096;
  --amber: #FF8A1F;
  --amber-ink: #07070A;
  --verified: #3FB7A8;
  --compiled: #F5D547;
  --alert: #FF5C35;

  --font-display: 'Space Grotesk', system-ui, -apple-system, 'Segoe UI', sans-serif;
  --font-text: 'Space Grotesk', system-ui, -apple-system, 'Segoe UI', sans-serif;
  --font-code: 'Space Mono', ui-monospace, 'SFMono-Regular', Consolas, monospace;

  --step-small: 0.875rem;
  --step-body: 1.0625rem;
  --step-lead: 1.5rem;
  --step-head: clamp(2rem, 3.6vw, 3.5rem);
  --step-display: clamp(3.6rem, 13.5vw, 12.25rem);

  --margin: clamp(1rem, 2.5vw, 2.25rem);
  --gutter: clamp(1rem, 2vw, 2rem);
  --radius: 0px;

  --ease-out: cubic-bezier(0.22, 1, 0.36, 1);
  --t-press: 140ms;
  --t-hover: 180ms;
  --t-reveal: 760ms;
}}

*, *::before, *::after {{ box-sizing: border-box; }}
html {{ -webkit-text-size-adjust: 100%; scroll-behavior: smooth; }}
body {{
  margin: 0;
  background: var(--void);
  color: var(--paper);
  font-family: var(--font-text);
  font-size: var(--step-body);
  line-height: 1.5;
  font-kerning: normal;
  text-rendering: optimizeLegibility;
  -webkit-font-smoothing: antialiased;
  overflow-x: hidden;
}}

h1, h2, h3, p, ul, dl, dd {{ margin: 0; }}
button, input {{ font: inherit; color: inherit; }}
button {{ background: none; border: 0; padding: 0; cursor: pointer; }}
a {{ color: inherit; text-decoration: none; }}
code, pre {{ font-family: var(--font-code); }}
.nums {{ font-variant-numeric: tabular-nums; }}
.sr-only {{ position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }}
::selection {{ background: var(--amber); color: var(--amber-ink); }}
:focus-visible {{ outline: 2px solid var(--amber); outline-offset: 3px; }}

/* ---------- Scroll progress rail (CSS-only) ---------- */
.scroll-rail {{
  position: fixed;
  top: 0;
  left: 0;
  width: 100%;
  height: 3px;
  background: var(--amber);
  transform-origin: left center;
  transform: scaleX(0);
  z-index: 60;
  pointer-events: none;
}}
@supports (animation-timeline: scroll()) {{
  @media (prefers-reduced-motion: no-preference) {{
    .scroll-rail {{
      animation: rail-grow linear both;
      animation-timeline: scroll(root);
    }}
    @keyframes rail-grow {{ from {{ transform: scaleX(0); }} to {{ transform: scaleX(1); }} }}
  }}
}}

/* ---------- Header (static poster bar, never overlaps content) ---------- */
.site-header {{
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding: 1.25rem var(--margin);
  background: var(--void);
  color: var(--paper);
}}
.wordmark {{
  font-weight: 700;
  font-size: var(--step-body);
  letter-spacing: -0.025em;
}}
.site-nav {{
  display: flex;
  align-items: center;
  gap: 1.5rem;
  font-size: var(--step-small);
  font-weight: 500;
}}
.site-nav a {{
  transition: color var(--t-hover) ease;
  text-underline-offset: 0.25em;
  text-decoration-thickness: 0.08em;
}}
@media (hover: hover) and (pointer: fine) {{
  .site-nav a:hover {{ color: var(--amber); text-decoration: underline; }}
}}

/* ---------- Chapter 1: Hero (Colour field + live assurance readout) ---------- */
.hero {{
  background: var(--void);
  color: var(--paper);
  min-height: calc(100svh - 4rem);
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  padding: clamp(1rem, 3.5vh, 2.75rem) var(--margin) clamp(1.5rem, 4.5vh, 3.5rem);
  gap: clamp(1.5rem, 4vh, 3.75rem);
}}
.hero-main {{
  display: grid;
  grid-template-columns: 1fr;
  gap: clamp(1.5rem, 3.5vw, 3.5rem);
  align-items: end;
}}
@media (min-width: 62em) {{
  .hero-main {{
    grid-template-columns: minmax(0, 1.45fr) minmax(19rem, 0.85fr);
    gap: clamp(2.5rem, 5vw, 5rem);
  }}
}}
.hero-title {{
  font-family: var(--font-display);
  font-weight: 700;
  font-size: var(--step-display);
  line-height: 0.86;
  letter-spacing: -0.055em;
  margin-left: -0.04em;
  max-width: 100%;
}}
.hero-title .line {{
  display: block;
  overflow: hidden;
  padding-bottom: 0.08em;
  margin-bottom: -0.08em;
}}
.hero-title [data-line] {{ display: block; }}

/* ---------- Real data-ui fragment: Assurance ladder breakdown ---------- */
.ladder-panel {{
  background: var(--midnight);
  padding: 1.15rem 1.25rem;
  display: grid;
  gap: 0.75rem;
}}
.ladder-head {{
  display: flex;
  justify-content: space-between;
  align-items: baseline;
  font-size: var(--step-small);
  color: var(--paper-dim);
}}
.ladder-head strong {{
  color: var(--paper);
  font-weight: 700;
  font-size: var(--step-body);
}}
.ladder-list {{
  display: grid;
  gap: 0.55rem;
}}
.ladder-row {{
  display: grid;
  gap: 0.25rem;
}}
@media (min-width: 62em) {{
  .ladder-panel {{
    padding: 1.5rem;
    gap: 1.1rem;
  }}
  .ladder-list {{ gap: 0.85rem; }}
  .ladder-row {{ gap: 0.35rem; }}
}}
.ladder-meta {{
  display: flex;
  justify-content: space-between;
  font-size: var(--step-small);
  color: var(--paper);
  font-variant-numeric: tabular-nums;
}}
.ladder-meta .l-count {{ color: var(--paper-dim); }}
.ladder-track {{
  width: 100%;
  height: 10px;
  background: var(--charcoal);
  overflow: hidden;
}}
.ladder-fill {{
  height: 100%;
  transform-origin: left center;
}}
.ladder-fill.is-verified {{ background: var(--verified); }}
.ladder-fill.is-latent {{ background: var(--amber); }}
.ladder-fill.is-compiled {{ background: var(--compiled); }}
.ladder-fill.is-failed {{ background: var(--alert); }}

.hero-foot {{
  display: flex;
  flex-direction: column;
  gap: 1.5rem;
}}
.hero-summary {{
  font-size: var(--step-lead);
  line-height: 1.3;
  letter-spacing: -0.015em;
  color: var(--paper);
  max-width: 34ch;
}}
.hero-meta {{
  margin-top: 0.65rem;
  font-size: var(--step-small);
  color: var(--paper-dim);
}}
.btn-primary {{
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-height: 3rem;
  padding: 0 1.65rem;
  background: var(--amber);
  color: var(--amber-ink);
  font-weight: 700;
  font-size: var(--step-body);
  border-radius: var(--radius);
  white-space: nowrap;
  align-self: flex-start;
  transition: transform var(--t-press) var(--ease-out), background-color var(--t-hover) ease;
}}
.btn-primary:active {{ transform: scale(0.97); }}
@media (hover: hover) and (pointer: fine) {{
  .btn-primary:hover {{ background: #FFA042; }}
}}
@media (min-width: 48em) {{
  .hero-foot {{
    flex-direction: row;
    align-items: flex-end;
    justify-content: space-between;
  }}
  .btn-primary {{ align-self: flex-end; }}
}}

/* ---------- Chapter 2: Summary statement (midnight field) ---------- */
.chapter-summary {{
  background: var(--midnight);
  color: var(--paper);
  min-height: 68svh;
  display: flex;
  flex-direction: column;
  justify-content: center;
  padding: clamp(4.5rem, 10vw, 8rem) var(--margin);
  gap: clamp(3rem, 6vw, 4.75rem);
}}
.statement {{
  font-size: var(--step-lead);
  line-height: 1.35;
  letter-spacing: -0.02em;
  color: var(--paper-dim);
  max-width: 48ch;
  font-weight: 400;
}}
.statement strong {{
  color: var(--paper);
  font-weight: 700;
  font-variant-numeric: tabular-nums;
}}
.kpi-strip {{
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: clamp(1.5rem, 3vw, 2.5rem) var(--gutter);
}}
@media (min-width: 52em) {{
  .kpi-strip {{ grid-template-columns: repeat(4, minmax(0, 1fr)); }}
}}
.kpi-val {{
  font-size: var(--step-head);
  font-weight: 700;
  line-height: 1;
  letter-spacing: -0.04em;
  color: var(--paper);
  font-variant-numeric: tabular-nums;
}}
.kpi-val.is-verified {{ color: var(--verified); }}
.kpi-val.is-amber {{ color: var(--amber); }}
.kpi-val.is-alert {{ color: var(--alert); }}
.kpi-label {{
  margin-top: 0.5rem;
  font-size: var(--step-small);
  color: var(--paper-dim);
}}

/* ---------- Chapter 3: Migration ledger (void field) ---------- */
.chapter-ledger {{
  background: var(--void);
  color: var(--paper);
  padding: clamp(4.5rem, 10vw, 8.5rem) var(--margin) clamp(5rem, 11vw, 9rem);
}}
.ledger-top {{
  display: flex;
  flex-direction: column;
  gap: 1.75rem;
  margin-bottom: clamp(2rem, 4vw, 3rem);
}}
@media (min-width: 60em) {{
  .ledger-top {{
    flex-direction: row;
    align-items: flex-end;
    justify-content: space-between;
  }}
}}
.section-head {{
  font-family: var(--font-display);
  font-size: var(--step-head);
  font-weight: 700;
  line-height: 1;
  letter-spacing: -0.04em;
}}
.controls {{
  display: flex;
  flex-direction: column;
  gap: 0.85rem;
  width: 100%;
}}
@media (min-width: 60em) {{
  .controls {{
    width: auto;
    align-items: flex-end;
  }}
}}
.filter-row {{
  display: flex;
  flex-wrap: wrap;
  gap: 0.45rem;
}}
.filter-btn {{
  min-height: 2.5rem;
  padding: 0 0.9rem;
  background: var(--charcoal);
  color: var(--paper);
  font-size: var(--step-small);
  font-weight: 500;
  border-radius: var(--radius);
  transition: background-color var(--t-hover) ease, color var(--t-hover) ease, transform var(--t-press) var(--ease-out);
}}
.filter-btn:active {{ transform: scale(0.97); }}
.filter-btn[aria-pressed="true"] {{
  background: var(--amber);
  color: var(--amber-ink);
  font-weight: 700;
}}
@media (hover: hover) and (pointer: fine) {{
  .filter-btn:not([aria-pressed="true"]):hover {{ background: var(--surface-hi); }}
}}
.search-input {{
  width: 100%;
  min-height: 2.75rem;
  padding: 0.55rem 0.95rem;
  background: var(--midnight);
  color: var(--paper);
  border: 0;
  border-radius: var(--radius);
  font-size: var(--step-body);
}}
.search-input::placeholder {{ color: var(--paper-dim); }}
@media (min-width: 60em) {{
  .search-input {{ width: 20rem; }}
}}

.ledger-head {{
  display: none;
  padding: 0.75rem 1.25rem;
  font-size: var(--step-small);
  color: var(--paper-dim);
  background: var(--void);
}}
@media (min-width: 56em) {{
  .ledger-head {{
    display: grid;
    grid-template-columns: minmax(0, 2.2fr) minmax(0, 1.15fr) minmax(0, 1.15fr) minmax(0, 1fr);
    gap: var(--gutter);
    align-items: center;
  }}
  .ledger-head .col-right {{ text-align: right; }}
}}

.ledger {{
  display: flex;
  flex-direction: column;
  gap: 0.5rem;
}}
.unit-row {{
  background: var(--midnight);
  transition: background-color var(--t-hover) ease;
}}
.unit-row[open] {{ background: var(--charcoal); }}
.unit-row.is-hidden {{ display: none; }}
.unit-summary {{
  list-style: none;
  cursor: pointer;
  padding: 1.05rem 1.15rem;
  display: grid;
  grid-template-columns: 1fr auto;
  gap: 0.35rem 0.75rem;
  align-items: baseline;
  transition: background-color var(--t-hover) ease;
}}
.unit-summary::-webkit-details-marker {{ display: none; }}
@media (hover: hover) and (pointer: fine) {{
  .unit-row:not([open]) .unit-summary:hover {{ background: var(--charcoal); }}
}}
.unit-name {{
  font-size: var(--step-lead);
  font-weight: 500;
  letter-spacing: -0.02em;
  color: var(--paper);
  grid-column: 1 / -1;
  overflow-wrap: break-word;
}}
.unit-tier {{
  font-size: var(--step-small);
  color: var(--paper-dim);
  grid-column: 1;
  grid-row: 2;
}}
.unit-verdict {{
  font-size: var(--step-small);
  font-weight: 700;
  grid-column: 2;
  grid-row: 2;
  text-align: right;
  white-space: nowrap;
}}
.unit-runs {{
  font-size: var(--step-small);
  color: var(--paper-dim);
  grid-column: 1 / -1;
  grid-row: 3;
  text-align: left;
  font-variant-numeric: tabular-nums;
}}
.verdict-verified {{ color: var(--verified); }}
.verdict-latent {{ color: var(--amber); }}
.verdict-compiled {{ color: var(--compiled); }}
.verdict-failed {{ color: var(--alert); }}

@media (min-width: 56em) {{
  .unit-summary {{
    grid-template-columns: minmax(0, 2.2fr) minmax(0, 1.15fr) minmax(0, 1.15fr) minmax(0, 1fr);
    gap: var(--gutter);
    align-items: center;
    padding: 1.25rem 1.25rem;
  }}
  .unit-name {{
    grid-column: auto;
  }}
  .unit-tier {{
    grid-column: auto;
    grid-row: auto;
    font-size: var(--step-body);
    color: var(--paper-dim);
  }}
  .unit-verdict {{
    grid-column: auto;
    grid-row: auto;
    text-align: left;
    font-size: var(--step-body);
  }}
  .unit-runs {{
    grid-column: auto;
    grid-row: auto;
    text-align: right;
    font-size: var(--step-body);
    color: var(--paper);
  }}
}}

.unit-row:not([open]) .unit-detail {{ display: none; }}
.unit-detail {{
  padding: 0 1.25rem 1.5rem;
  display: grid;
  gap: 1.25rem;
}}
.contracts {{
  display: grid;
  grid-template-columns: 1fr;
  gap: 1rem;
}}
@media (min-width: 56em) {{
  .contracts {{ grid-template-columns: repeat(2, minmax(0, 1fr)); }}
}}
.contract-block {{
  background: var(--void);
  padding: 1rem 1.15rem;
}}
.contract-top {{
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin-bottom: 0.65rem;
  font-size: var(--step-small);
  color: var(--paper-dim);
}}
.copy-btn {{
  font-size: var(--step-small);
  color: var(--amber);
  font-weight: 500;
  padding: 0.25rem 0.5rem;
  min-height: 2rem;
}}
.copy-btn:hover {{ text-decoration: underline; text-underline-offset: 0.2em; }}
.contract-code {{
  display: block;
  font-size: var(--step-small);
  line-height: 1.55;
  color: var(--paper);
  overflow-x: auto;
  white-space: pre-wrap;
  word-break: break-word;
}}
.detail-metrics {{
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 1rem 1.5rem;
}}
@media (min-width: 48em) {{
  .detail-metrics {{ grid-template-columns: repeat(5, minmax(0, 1fr)); }}
}}
.dm-label {{
  font-size: var(--step-small);
  color: var(--paper-dim);
}}
.dm-val {{
  margin-top: 0.2rem;
  font-size: var(--step-body);
  font-weight: 700;
  color: var(--paper);
  font-variant-numeric: tabular-nums;
}}
.detail-notes {{
  font-size: var(--step-body);
  color: var(--paper-dim);
  max-width: 60ch;
}}
.detail-notes strong {{ color: var(--paper); }}
.report-pre {{
  margin: 0;
  padding: 1rem 1.15rem;
  background: var(--void);
  color: var(--paper);
  font-size: var(--step-small);
  line-height: 1.5;
  overflow-x: auto;
  white-space: pre-wrap;
  word-break: break-word;
}}
.empty-state {{
  padding: 2.5rem 1.25rem;
  background: var(--midnight);
  color: var(--paper-dim);
  font-size: var(--step-body);
}}
.empty-state.is-hidden {{ display: none; }}
.ledger-status {{
  margin-top: 1rem;
  font-size: var(--step-small);
  color: var(--paper-dim);
}}

/* ---------- Chapter 4: Footer (warm paper field) ---------- */
.chapter-footer {{
  background: var(--paper);
  color: var(--void);
  padding: clamp(4rem, 10vw, 7rem) var(--margin) clamp(1.75rem, 4vw, 2.5rem);
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  min-height: 70svh;
}}
.footer-mark {{
  font-family: var(--font-display);
  font-weight: 700;
  font-size: var(--step-display);
  line-height: 0.88;
  letter-spacing: -0.055em;
  color: var(--void);
  margin-left: -0.04em;
}}
.footer-mid {{
  display: grid;
  grid-template-columns: 1fr;
  gap: 2.5rem;
  margin-top: clamp(3rem, 7vw, 5.5rem);
}}
@media (min-width: 52em) {{
  .footer-mid {{ grid-template-columns: 5fr 7fr; align-items: start; }}
}}
.footer-note {{
  font-size: var(--step-lead);
  line-height: 1.32;
  letter-spacing: -0.015em;
  color: var(--void);
  max-width: 36ch;
}}
.footer-links {{
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 1.5rem 2rem;
  font-size: var(--step-body);
}}
@media (min-width: 40em) {{
  .footer-links {{ grid-template-columns: repeat(3, minmax(0, 1fr)); }}
}}
.footer-links a {{
  display: inline-block;
  padding-block: 0.2rem;
  text-decoration: underline;
  text-decoration-color: rgba(7, 7, 10, 0.35);
  text-decoration-thickness: 0.08em;
  text-underline-offset: 0.22em;
  transition: text-decoration-color var(--t-hover) ease, color var(--t-hover) ease;
}}
.footer-links a:hover {{
  text-decoration-color: currentColor;
  color: #000000;
}}
.footer-bottom {{
  margin-top: clamp(3rem, 8vw, 5.5rem);
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  align-items: center;
  gap: 1rem;
  font-size: var(--step-small);
  color: #3F3C37;
}}
.footer-bottom a {{
  font-weight: 700;
  color: var(--void);
  text-decoration: underline;
  text-underline-offset: 0.22em;
}}

/* ---------- Motion (progressive enhancement, respects reduced motion) ---------- */
@media (prefers-reduced-motion: no-preference) {{
  .js .hero-title [data-line] {{
    transform: translateY(106%);
    animation: line-up 820ms var(--ease-out) forwards;
    animation-delay: calc(var(--i, 0) * 100ms + 90ms);
  }}
  .js [data-rise] {{
    opacity: 0;
    transform: translateY(18px);
    animation: rise var(--t-reveal) var(--ease-out) forwards;
    animation-delay: calc(var(--i, 0) * 85ms + 180ms);
  }}
  .js [data-reveal] {{
    opacity: 0;
    transform: translateY(20px);
    transition: opacity 640ms var(--ease-out), transform 760ms var(--ease-out);
  }}
  .js [data-reveal].is-in {{
    opacity: 1;
    transform: none;
  }}
}}
@keyframes line-up {{ to {{ transform: none; }} }}
@keyframes rise {{ to {{ opacity: 1; transform: none; }} }}
</style>
</head>
<body>
<div class="scroll-rail" aria-hidden="true"></div>
<header class="site-header" id="site-header">
  <a class="wordmark" href="#top">Ferrite</a>
  <nav class="site-nav" aria-label="Report navigation">
    <a href="#summary">Summary</a>
    <a href="#ledger">Ledger</a>
  </nav>
</header>

<main>
  <section class="hero" id="top" data-theme="dark">
    <div class="hero-main">
      <h1 class="hero-title">
        <span class="line"><span data-line style="--i:0">Ferrite</span></span>
        <span class="line"><span data-line style="--i:1">report</span></span>
      </h1>
      {ladder_html}
    </div>
    <div class="hero-foot">
      <div data-rise style="--i:2">
        <p class="hero-summary">Verified C-to-Rust migration evidence for {lib_name}.</p>
        <p class="hero-meta nums">Version {version} · {total_units} migration unit{unit_plural} · {total_execs} differential executions</p>
      </div>
      <a class="btn-primary" href="#ledger" data-rise style="--i:3">Inspect units</a>
    </div>
  </section>

  <section class="chapter-summary" id="summary" data-theme="dark">
    <h2 class="sr-only">Run summary</h2>
    <p class="statement" data-reveal>{statement_html}</p>
    <div class="kpi-strip">
      <div data-reveal>
        <div class="kpi-val is-verified">{verified_count}</div>
        <div class="kpi-label">Verified (L2–L4)</div>
      </div>
      <div data-reveal>
        <div class="kpi-val">{total_execs}</div>
        <div class="kpi-label">Differential executions</div>
      </div>
      <div data-reveal>
        <div class="kpi-val is-amber">{count_latent}</div>
        <div class="kpi-label">Latent C bugs triaged</div>
      </div>
      <div data-reveal>
        <div class="kpi-val {unsafe_cls}">{total_unsafe}</div>
        <div class="kpi-label">Unsafe Rust lines</div>
      </div>
    </div>
  </section>

  <section class="chapter-ledger" id="ledger" data-theme="dark">
    <div class="ledger-top">
      <h2 class="section-head" data-reveal>Unit ledger</h2>
      <div class="controls" data-reveal>
        <div class="filter-row" role="group" aria-label="Filter migration units">
          <button type="button" class="filter-btn" data-filter="all" aria-pressed="true">All ({total_units})</button>
          <button type="button" class="filter-btn" data-filter="verified" aria-pressed="false">Verified ({count_verified})</button>
          <button type="button" class="filter-btn" data-filter="latent" aria-pressed="false">Latent bug ({count_latent})</button>
          <button type="button" class="filter-btn" data-filter="compiled" aria-pressed="false">Compiled ({count_compiled})</button>
          <button type="button" class="filter-btn" data-filter="failed" aria-pressed="false">Failed ({count_failed})</button>
        </div>
        <label class="sr-only" for="unit-search">Search units</label>
        <input id="unit-search" class="search-input" type="search" placeholder="Search function or signature…" autocomplete="off">
      </div>
    </div>

    <div class="ledger-head" aria-hidden="true">
      <span>Migration unit</span>
      <span>Assurance</span>
      <span>Verdict</span>
      <span class="col-right">Executions</span>
    </div>

    <div class="ledger" id="ledger-list">
      {rows_html}
      <p class="empty-state is-hidden" id="ledger-empty">No migration units match the current filter.</p>
    </div>
    <p class="ledger-status nums" id="ledger-status" aria-live="polite">Showing {total_units} of {total_units} unit{unit_plural}. Select any row to inspect C and Rust contracts.</p>
  </section>
</main>

<footer class="chapter-footer" id="about" data-theme="light">
  <p class="footer-mark" data-reveal>Ferrite</p>
  <div class="footer-mid">
    <p class="footer-note" data-reveal>Differential fuzzing gives strong empirical evidence, not formal proof. Every verdict comes from execution.</p>
    <div class="footer-links" data-reveal>
      <div><a href="#top">Overview</a></div>
      <div><a href="#summary">Run summary</a></div>
      <div><a href="#ledger">Unit ledger</a></div>
      <div><a href="https://github.com/DGP2020/ferrite" target="_blank" rel="noopener noreferrer">GitHub repository &#8599;</a></div>
      <div><a href="https://dgp2020.github.io/ferrite/ferrite/index.html" target="_blank" rel="noopener noreferrer">API reference &#8599;</a></div>
      <div><a href="https://github.com/DGP2020/ferrite/blob/main/docs/VERIFICATION_ENGINE.md" target="_blank" rel="noopener noreferrer">Methodology &#8599;</a></div>
    </div>
  </div>
  <div class="footer-bottom">
    <span>Ferrite C-to-Rust migration agent · Library {lib_name} · Apache 2.0</span>
    <a href="#top">Back to top</a>
  </div>
</footer>

<script>
(() => {{
  const rows = Array.from(document.querySelectorAll('.unit-row'));
  const buttons = Array.from(document.querySelectorAll('.filter-btn'));
  const search = document.getElementById('unit-search');
  const status = document.getElementById('ledger-status');
  const empty = document.getElementById('ledger-empty');
  let active = 'all';

  function applyFilter() {{
    const q = (search ? search.value : '').trim().toLowerCase();
    let shown = 0;
    for (const row of rows) {{
      const matchCat = active === 'all' || row.dataset.category === active;
      const matchText = !q || row.dataset.search.includes(q);
      const ok = matchCat && matchText;
      row.classList.toggle('is-hidden', !ok);
      if (ok) shown++;
    }}
    if (empty) empty.classList.toggle('is-hidden', shown > 0);
    if (status) status.textContent = `Showing ${{shown}} of ${{rows.length}} unit${{rows.length === 1 ? '' : 's'}}. Select any row to inspect C and Rust contracts.`;
  }}

  for (const btn of buttons) {{
    btn.addEventListener('click', () => {{
      active = btn.dataset.filter || 'all';
      for (const b of buttons) b.setAttribute('aria-pressed', String(b === btn));
      applyFilter();
    }});
  }}
  if (search) search.addEventListener('input', applyFilter);

  document.addEventListener('click', (e) => {{
    const btn = e.target.closest('.copy-btn');
    if (!btn || !navigator.clipboard) return;
    const code = btn.closest('.contract-block')?.querySelector('code');
    if (!code) return;
    navigator.clipboard.writeText(code.textContent || '').then(() => {{
      const prev = btn.textContent;
      btn.textContent = 'Copied';
      setTimeout(() => {{ btn.textContent = prev; }}, 1200);
    }}).catch(() => {{}});
  }});

  if ('IntersectionObserver' in window) {{
    const revealIO = new IntersectionObserver((entries) => {{
      for (const entry of entries) {{
        if (entry.isIntersecting) {{
          entry.target.classList.add('is-in');
          revealIO.unobserve(entry.target);
        }}
      }}
    }}, {{ rootMargin: '0px 0px -8% 0px', threshold: 0.05 }});
    document.querySelectorAll('[data-reveal]').forEach((el) => revealIO.observe(el));
  }} else {{
    document.querySelectorAll('[data-reveal]').forEach((el) => el.classList.add('is-in'));
  }}
}})();
</script>
</body>
</html>
"##,
            lib_name = safe_lib_name,
            version = config.version,
            total_units = stats.total,
            unit_plural = if stats.total == 1 { "" } else { "s" },
            total_execs = format_num(stats.total_execs),
            ladder_html = ladder_html,
            statement_html = statement_html,
            verified_count = verified_count,
            count_verified = count_verified,
            count_latent = count_latent,
            count_compiled = count_compiled,
            count_failed = count_failed,
            total_unsafe = stats.total_unsafe,
            unsafe_cls = if stats.total_unsafe > 0 {
                "is-alert"
            } else {
                ""
            },
            rows_html = rows_html,
        )
    }

    /// Write standalone HTML dashboard artifact.
    pub fn write_html(
        config: &LibraryConfig,
        reports: &[FunctionReport],
        out_path: &Path,
    ) -> anyhow::Result<()> {
        let html = Self::render_html(config, reports);
        std::fs::write(out_path, html)?;
        Ok(())
    }
}

fn build_assurance_ladder(stats: &SummaryCounts) -> String {
    let denom = stats.total.max(1) as f64;
    let pct = |n: usize| -> f64 { (n as f64 / denom) * 100.0 };

    format!(
        r#"<div class="ladder-panel" data-ui data-rise style="--i:2" aria-label="Assurance ladder breakdown">
  <div class="ladder-head">
    <strong>Assurance ladder</strong>
    <span class="nums">{total} units</span>
  </div>
  <div class="ladder-list">
    <div class="ladder-row">
      <div class="ladder-meta"><span>L4 hybrid test suite</span><span class="l-count">{l4}</span></div>
      <div class="ladder-track"><div class="ladder-fill is-verified" style="width:{l4_pct:.1}%"></div></div>
    </div>
    <div class="ladder-row">
      <div class="ladder-meta"><span>L3 stateful fuzzing</span><span class="l-count">{l3}</span></div>
      <div class="ladder-track"><div class="ladder-fill is-verified" style="width:{l3_pct:.1}%"></div></div>
    </div>
    <div class="ladder-row">
      <div class="ladder-meta"><span>L2 differential fuzzing</span><span class="l-count">{l2}</span></div>
      <div class="ladder-track"><div class="ladder-fill is-verified" style="width:{l2_pct:.1}%"></div></div>
    </div>
    <div class="ladder-row">
      <div class="ladder-meta"><span>Latent C bugs triaged</span><span class="l-count">{latent}</span></div>
      <div class="ladder-track"><div class="ladder-fill is-latent" style="width:{latent_pct:.1}%"></div></div>
    </div>
    <div class="ladder-row">
      <div class="ladder-meta"><span>L0–L1 compiled</span><span class="l-count">{compiled}</span></div>
      <div class="ladder-track"><div class="ladder-fill is-compiled" style="width:{compiled_pct:.1}%"></div></div>
    </div>
    <div class="ladder-row">
      <div class="ladder-meta"><span>Diverged / failed</span><span class="l-count">{failed}</span></div>
      <div class="ladder-track"><div class="ladder-fill is-failed" style="width:{failed_pct:.1}%"></div></div>
    </div>
  </div>
</div>"#,
        total = stats.total,
        l4 = stats.l4,
        l4_pct = pct(stats.l4),
        l3 = stats.l3,
        l3_pct = pct(stats.l3),
        l2 = stats.l2,
        l2_pct = pct(stats.l2),
        latent = stats.latent_bugs,
        latent_pct = pct(stats.latent_bugs),
        compiled = stats.l0_l1,
        compiled_pct = pct(stats.l0_l1),
        failed = stats.failed,
        failed_pct = pct(stats.failed),
    )
}

fn build_summary_statement(
    stats: &SummaryCounts,
    compile_ok: usize,
    safe_lib_name: &str,
) -> String {
    if stats.total == 0 {
        return format!(
            "No migration units were recorded for <strong>{}</strong> in this run.",
            safe_lib_name
        );
    }

    let unit_word = if stats.total == 1 { "unit" } else { "units" };
    let bug_word = if stats.latent_bugs == 1 {
        "latent C bug"
    } else {
        "latent C bugs"
    };
    let unsafe_word = if stats.total_unsafe == 1 {
        "unsafe line"
    } else {
        "unsafe lines"
    };

    format!(
        "Across <strong>{execs}</strong> differential runs, <strong>{compile_ok}&nbsp;of&nbsp;{total}</strong> {unit_word} compiled cleanly, <strong>{verified}</strong> reached L2–L4 verification, <strong>{bugs}</strong> {bug_word} surfaced under triage, and <strong>{unsafe_lines}</strong> {unsafe_word} entered Rust.",
        execs = format_num(stats.total_execs),
        compile_ok = compile_ok,
        total = stats.total,
        unit_word = unit_word,
        verified = stats.verified_total(),
        bugs = stats.latent_bugs,
        bug_word = bug_word,
        unsafe_lines = stats.total_unsafe,
        unsafe_word = unsafe_word,
    )
}

fn build_ledger_rows(reports: &[FunctionReport]) -> String {
    let mut out = String::new();
    for (idx, rep) in reports.iter().enumerate() {
        let (category, verdict_label) = verdict_presentation(rep);
        let tier_label = assurance_label(rep.verdict.assurance_level);
        let verdict_class = match category {
            "verified" => "verdict-verified",
            "latent" => "verdict-latent",
            "compiled" => "verdict-compiled",
            _ => "verdict-failed",
        };

        let safe_name = html_escape(&rep.unit.name);
        let safe_c_sig = html_escape(&rep.unit.signature);
        let safe_rust_sig = html_escape(&rep.unit.rust_contract_sig);
        let safe_source_ref = html_escape(&rep.unit.source_ref);
        let safe_notes = html_escape(&rep.verdict.notes);
        let search_blob = html_escape(&format!(
            "{} {} {} {} {}",
            rep.unit.name,
            rep.unit.signature,
            rep.unit.rust_contract_sig,
            verdict_label,
            tier_label
        ))
        .to_lowercase();

        let extra_blocks = build_extra_diagnostics(rep);
        let open_attr = if idx == 0 && reports.len() <= 3 {
            " open"
        } else {
            ""
        };

        let _ = write!(
            out,
            r#"<details class="unit-row" data-category="{category}" data-search="{search_blob}" data-reveal{open_attr}>
  <summary class="unit-summary">
    <span class="unit-name">{safe_name}</span>
    <span class="unit-tier">{tier_label}</span>
    <span class="unit-verdict {verdict_class}">{verdict_label}</span>
    <span class="unit-runs">{execs} runs</span>
  </summary>
  <div class="unit-detail">
    <div class="contracts">
      <div class="contract-block">
        <div class="contract-top">
          <span>C signature</span>
          <button type="button" class="copy-btn" aria-label="Copy C signature for {safe_name}">Copy</button>
        </div>
        <code class="contract-code">{safe_c_sig}</code>
      </div>
      <div class="contract-block">
        <div class="contract-top">
          <span>Rust contract</span>
          <button type="button" class="copy-btn" aria-label="Copy Rust contract for {safe_name}">Copy</button>
        </div>
        <code class="contract-code">{safe_rust_sig}</code>
      </div>
    </div>
    <dl class="detail-metrics">
      <div><dt class="dm-label">C coverage</dt><dd class="dm-val">{c_cov}</dd></div>
      <div><dt class="dm-label">Rust coverage</dt><dd class="dm-val">{r_cov}</dd></div>
      <div><dt class="dm-label">Plateau</dt><dd class="dm-val">{plateau}</dd></div>
      <div><dt class="dm-label">Unsafe lines</dt><dd class="dm-val">{unsafe_lines}</dd></div>
      <div><dt class="dm-label">Source</dt><dd class="dm-val">{safe_source_ref}</dd></div>
    </dl>
    <p class="detail-notes"><strong>Verification notes:</strong> {safe_notes}</p>
    {extra_blocks}
  </div>
</details>
"#,
            category = category,
            search_blob = search_blob,
            open_attr = open_attr,
            safe_name = safe_name,
            tier_label = tier_label,
            verdict_class = verdict_class,
            verdict_label = verdict_label,
            execs = format_num(rep.verdict.executions),
            safe_c_sig = safe_c_sig,
            safe_rust_sig = safe_rust_sig,
            c_cov = format_coverage(rep.verdict.coverage_c_percent),
            r_cov = format_coverage(rep.verdict.coverage_rust_percent),
            plateau = if rep.verdict.coverage_plateaued {
                "Reached"
            } else {
                "Active"
            },
            unsafe_lines = rep.unsafe_line_count,
            safe_source_ref = safe_source_ref,
            safe_notes = safe_notes,
            extra_blocks = extra_blocks,
        );
    }
    out
}

fn build_extra_diagnostics(rep: &FunctionReport) -> String {
    let mut extra = String::new();
    if let Some(ref bytes) = rep.verdict.counterexample {
        let hex_preview: Vec<String> = bytes
            .iter()
            .take(64)
            .map(|b| format!("{:02X}", b))
            .collect();
        let suffix = if bytes.len() > 64 {
            format!(" … ({} bytes total)", bytes.len())
        } else {
            String::new()
        };
        let _ = write!(
            extra,
            r#"<pre class="report-pre"><code>Counterexample bytes: {}{}</code></pre>"#,
            hex_preview.join(" "),
            suffix
        );
    }
    if let Some(ref report) = rep.verdict.asan_report {
        let _ = write!(
            extra,
            r#"<pre class="report-pre"><code>{}</code></pre>"#,
            html_escape(report)
        );
    }
    extra
}

fn verdict_presentation(rep: &FunctionReport) -> (&'static str, &'static str) {
    match rep.verdict.kind {
        VerdictKind::CLatentBug => ("latent", "Latent C bug"),
        VerdictKind::Diverged => ("failed", "Diverged"),
        VerdictKind::HarnessFailed => ("failed", "Harness failed"),
        VerdictKind::CompileFailed => ("failed", "Compile failed"),
        VerdictKind::Equivalent => match rep.verdict.assurance_level {
            Some(AssuranceLevel::L4 | AssuranceLevel::L3 | AssuranceLevel::L2) => {
                ("verified", "Equivalent")
            }
            Some(AssuranceLevel::L1 | AssuranceLevel::L0) => ("compiled", "Compiled"),
            None => ("failed", "Unverified"),
        },
    }
}

fn assurance_label(level: Option<AssuranceLevel>) -> &'static str {
    match level {
        Some(AssuranceLevel::L4) => "L4 hybrid",
        Some(AssuranceLevel::L3) => "L3 stateful",
        Some(AssuranceLevel::L2) => "L2 differential",
        Some(AssuranceLevel::L1) => "L1 unit tests",
        Some(AssuranceLevel::L0) => "L0 compiled",
        None => "Unverified",
    }
}

fn format_coverage(value: Option<f64>) -> String {
    value
        .map(|v| format!("{v:.1}%"))
        .unwrap_or_else(|| "N/A".to_string())
}

fn format_num(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn html_escape(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{LibraryMeta, MigrationUnit, UnitStatus, Verdict};

    fn sample_config() -> LibraryConfig {
        LibraryConfig {
            version: 2,
            library: LibraryMeta {
                name: "ferrite_bench_lite".into(),
                compile_commands: None,
                include_dirs: vec![],
                source_files: vec![],
                build_cmd: None,
                test_cmd: None,
            },
            clusters: std::collections::HashMap::new(),
            defines: vec![],
            skip: vec![],
        }
    }

    fn make_report(
        name: &str,
        c_sig: &str,
        rust_sig: &str,
        kind: VerdictKind,
        level: Option<AssuranceLevel>,
        execs: u64,
        notes: &str,
    ) -> FunctionReport {
        FunctionReport {
            unit: MigrationUnit {
                id: format!("fn_{name}"),
                name: name.into(),
                signature: c_sig.into(),
                rust_contract_sig: rust_sig.into(),
                source_ref: format!("{name}.c:1"),
                source_body: String::new(),
                callees: vec![],
                features: Default::default(),
                status: UnitStatus::Verified,
                assurance_level: level,
            },
            verdict: Verdict {
                kind,
                assurance_level: level,
                executions: execs,
                coverage_c_percent: Some(96.4),
                coverage_rust_percent: Some(98.2),
                coverage_plateaued: true,
                miri_ok: Some(true),
                counterexample: None,
                asan_report: None,
                notes: notes.into(),
            },
            attempt_count: 1,
            total_tokens: None,
            total_cost_usd: 0.0,
            total_latency_ms: 42,
            unsafe_line_count: 0,
        }
    }

    #[test]
    fn html_has_no_external_js_and_counts_all_tiers() {
        let mut bug = make_report(
            "bug_signed_overflow_abs",
            "int bug_signed_overflow_abs(int x)",
            "pub fn bug_signed_overflow_abs(x: i32) -> i32",
            VerdictKind::CLatentBug,
            Some(AssuranceLevel::L2),
            10_012,
            "UBSan caught signed negation overflow on INT_MIN.",
        );
        bug.verdict.counterexample = Some(vec![0x00, 0x00, 0x00, 0x80]);
        bug.verdict.asan_report = Some("runtime error: negation of -2147483648 <ub>".into());

        let reports = vec![
            make_report(
                "adler32_step",
                "uint32_t adler32_step(uint32_t adler, const uint8_t *buf, size_t len)",
                "pub fn adler32_step(adler: u32, buf: &[u8]) -> u32",
                VerdictKind::Equivalent,
                Some(AssuranceLevel::L4),
                10_012,
                "Passed RFC 1950 vectors in hybrid C+Rust build.",
            ),
            make_report(
                "ringbuf_next_idx",
                "size_t ringbuf_next_idx(size_t idx, size_t cap)",
                "pub fn ringbuf_next_idx(idx: usize, cap: usize) -> usize",
                VerdictKind::Equivalent,
                Some(AssuranceLevel::L3),
                10_012,
                "Stateful sequence fuzzing clean.",
            ),
            bug,
            make_report(
                "broken_parse",
                "int broken_parse(const char *s)",
                "pub fn broken_parse(s: &str) -> i32",
                VerdictKind::Diverged,
                Some(AssuranceLevel::L0),
                1_204,
                "Output mismatch on empty input.",
            ),
        ];

        let html = Dashboard::render_html(&sample_config(), &reports);
        assert!(
            !html.contains("<script src="),
            "Must not load external JS bundles"
        );
        assert!(
            html.contains("Space+Grotesk"),
            "Must use Space Grotesk typography"
        );
        assert!(html.contains("L4 hybrid"));
        assert!(html.contains("L3 stateful"));
        assert!(html.contains("Latent C bug"));
        assert!(html.contains("00 00 00 80"));
        assert!(html.contains("&lt;ub&gt;"));
        assert!(html.contains("Verified (2)"));
        assert!(html.contains("Latent bug (1)"));
        assert!(html.contains("Failed (1)"));
        assert!(html.contains("target=\"_blank\" rel=\"noopener noreferrer\""));
        assert!(html.contains("docs/VERIFICATION_ENGINE.md"));

        let mut total_js_bytes = 0usize;
        let mut cursor = html.as_str();
        while let Some(start) = cursor.find("<script>") {
            let after_open = &cursor[start + "<script>".len()..];
            let end = after_open.find("</script>").expect("closing script tag");
            total_js_bytes += end;
            cursor = &after_open[end + "</script>".len()..];
        }
        assert!(
            total_js_bytes < 3000,
            "Total inline JS should stay compact (<3KB), got {} bytes",
            total_js_bytes
        );
    }

    #[test]
    fn empty_reports_render_safely() {
        let html = Dashboard::render_html(&sample_config(), &[]);
        assert!(html.contains("No migration units were recorded"));
        assert!(html.contains("All (0)"));
    }

    #[test]
    fn format_num_inserts_commas() {
        assert_eq!(format_num(0), "0");
        assert_eq!(format_num(999), "999");
        assert_eq!(format_num(10012), "10,012");
        assert_eq!(format_num(340408), "340,408");
    }

    #[test]
    #[ignore = "Generates visual preview HTML when FERRITE_PREVIEW_OUT is set"]
    fn write_preview_html() {
        let out_path = match std::env::var("FERRITE_PREVIEW_OUT") {
            Ok(p) if !p.is_empty() => p,
            _ => return,
        };
        let mut overflow = make_report(
            "bug_signed_overflow_abs",
            "int bug_signed_overflow_abs(int x)",
            "pub fn bug_signed_overflow_abs(x: i32) -> i32",
            VerdictKind::CLatentBug,
            Some(AssuranceLevel::L2),
            10_012,
            "UBSan caught signed negation overflow on INT_MIN; Rust saturating_abs() returns i32::MAX safely.",
        );
        overflow.verdict.counterexample = Some(vec![0x00, 0x00, 0x00, 0x80]);
        overflow.verdict.asan_report = Some(
            "runtime error: negation of -2147483648 cannot be represented in type 'int'; cast to an unsigned type".into(),
        );

        let mut oob_write = make_report(
            "bug_oob_write_reset",
            "void bug_oob_write_reset(uint8_t *buf, size_t len)",
            "pub fn bug_oob_write_reset(buf: &mut [u8])",
            VerdictKind::CLatentBug,
            Some(AssuranceLevel::L2),
            10_012,
            "AddressSanitizer detected stack-buffer-overflow at buf[len]; Rust slice iterator stays in bounds.",
        );
        oob_write.verdict.asan_report = Some(
            "ERROR: AddressSanitizer: stack-buffer-overflow WRITE of size 1 at index 4".into(),
        );

        let reports = vec![
            make_report(
                "adler32_step",
                "uint32_t adler32_step(uint32_t adler, const uint8_t *buf, size_t len)",
                "pub fn adler32_step(adler: u32, buf: &[u8]) -> u32",
                VerdictKind::Equivalent,
                Some(AssuranceLevel::L4),
                10_012,
                "Matches original C and passes RFC 1950 test vectors in hybrid C+Rust build.",
            ),
            make_report(
                "crc32_buf",
                "uint32_t crc32_buf(const uint8_t *buf, size_t len)",
                "pub fn crc32_buf(buf: &[u8]) -> u32",
                VerdictKind::Equivalent,
                Some(AssuranceLevel::L4),
                10_012,
                "Matches IEEE 802.3 vector 0xCBF43926 through generated source shim.",
            ),
            make_report(
                "ringbuf_next_idx",
                "size_t ringbuf_next_idx(size_t idx, size_t cap)",
                "pub fn ringbuf_next_idx(idx: usize, cap: usize) -> usize",
                VerdictKind::Equivalent,
                Some(AssuranceLevel::L3),
                10_012,
                "Stateful push/pop/len sequence fuzzing clean with zero drift.",
            ),
            make_report(
                "clamp_i32",
                "int32_t clamp_i32(int32_t val, int32_t min, int32_t max)",
                "pub fn clamp_i32(val: i32, min: i32, max: i32) -> i32",
                VerdictKind::Equivalent,
                Some(AssuranceLevel::L2),
                10_012,
                "Differential campaign plateaued across boundary scalar seeds.",
            ),
            make_report(
                "sum_bytes",
                "uint32_t sum_bytes(const uint8_t *buf, size_t len)",
                "pub fn sum_bytes(buf: &[u8]) -> u32",
                VerdictKind::Equivalent,
                Some(AssuranceLevel::L2),
                10_012,
                "Zero divergences across empty, single-byte, and canary-guarded slices.",
            ),
            make_report(
                "fnv1a_hash32",
                "uint32_t fnv1a_hash32(const uint8_t *buf, size_t len)",
                "pub fn fnv1a_hash32(buf: &[u8]) -> u32",
                VerdictKind::Equivalent,
                Some(AssuranceLevel::L2),
                10_012,
                "Exact wrapping arithmetic match under debug and release profiles.",
            ),
            make_report(
                "hex_nibble",
                "int hex_nibble(char c)",
                "pub fn hex_nibble(c: char) -> i32",
                VerdictKind::Equivalent,
                Some(AssuranceLevel::L2),
                10_012,
                "All ASCII digit and hex range transitions match C.",
            ),
            overflow,
            oob_write,
            make_report(
                "parse_u16_dec",
                "int parse_u16_dec(const char *s, uint16_t *out)",
                "pub fn parse_u16_dec(s: &str) -> Result<u16, ()>",
                VerdictKind::Equivalent,
                Some(AssuranceLevel::L0),
                0,
                "Compiled cleanly and passed syn signature audit; queued for differential fuzzing.",
            ),
        ];

        Dashboard::write_html(&sample_config(), &reports, Path::new(&out_path))
            .expect("write preview HTML");
    }
}
