//! Autopsy Report Engine (FR-015, FR-017, FR-028)
//!
//! Provides deterministic canonical JSON formatting conforming strictly to
//! `schemas/autopsy-result.schema.json`, human-readable terminal summaries,
//! and SARIF 2.1.0 integration for CI and code-scanning systems.

use autopsy_diff::SemanticDiff;
use autopsy_domain::{CoverageState, Finding, Severity};
use autopsy_evidence::EvidenceReceipt;
use autopsy_impact::{EdgeGrade, ImpactResult};
use blake3::Hasher;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ReportError {
    #[error("Serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("Validation error: {0}")]
    Validation(String),
}

/// Root report model matching `schemas/autopsy-result.schema.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutopsyReport {
    pub schema_version: String,
    pub run: RunMetadata,
    pub snapshots: Vec<SnapshotSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_set: Option<ChangeSetSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub impact: Option<ImpactSummary>,
    pub findings: Vec<FindingSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<Vec<EvidenceSummary>>,
    pub coverage: CoverageSummary,
    pub result_digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunMetadata {
    pub run_id: String,
    pub command: String,
    pub analyzer_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    pub result_digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotSummary {
    pub snapshot_id: String,
    pub revision: String,
    pub config_hash: String,
    pub file_set_digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeSetSummary {
    pub before_snapshot_id: String,
    pub after_snapshot_id: String,
    pub file_deltas: Vec<serde_json::Value>,
    pub symbol_deltas: Vec<serde_json::Value>,
    pub contract_deltas: Vec<serde_json::Value>,
    pub edge_deltas: Vec<serde_json::Value>,
}

/// Counts for impact tiers (L5 summary mode).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactCounts {
    pub likely: usize,
    pub possible: usize,
    pub total: usize,
}

/// Tiered item entry in impact summary (L5 summary mode).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactTierItem {
    pub id: String,
    pub grade: u32,
    pub hops: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weakest_link: Option<String>,
}

/// Compact summary of impact tiers for token-efficient agent consumption (Tier 3.1 & L5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactSummaryTiers {
    pub seed: String,
    pub counts: ImpactCounts,
    pub likely_top: Vec<ImpactTierItem>,
    pub possible_top: Vec<ImpactTierItem>,
    pub truncated: bool,
    pub impact_digest: String,
    pub full_via: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactSummary {
    pub query: serde_json::Value,
    /// Complete impacted set (evidence completeness; lexical order).
    pub impacted_entities: Vec<String>,
    /// High-confidence impacted entities (bottleneck confidence >= Resolved).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub likely_affected: Vec<String>,
    /// Secondary or name-level impacted entities (bottleneck confidence < Resolved).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub possibly_affected: Vec<String>,
    /// Ranked shortlist: entities ordered by shortest-path distance
    /// (then lexical), sliced to the requested top-k. Empty when no
    /// top-k was requested.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ranked_top: Vec<String>,
    /// Full impacted count (equals `impacted_entities.len()`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_impacted: Option<usize>,
    /// Compact summary tiers (populated in summary mode or when tiers requested).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<ImpactSummaryTiers>,
    pub paths: Vec<serde_json::Value>,
    pub traversal_profile: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindingSummary {
    pub id: String,
    pub rule_id: String,
    pub status: String,
    pub severity: String,
    pub message: String,
    pub entities: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceSummary {
    pub finding_id: String,
    pub rule_id: String,
    pub locations: Vec<LocationSummary>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub paths: Vec<serde_json::Value>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub deltas: Vec<serde_json::Value>,
    pub evidence_digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocationSummary {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverageSummary {
    pub state: String,
    pub unsupported_constructs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files_scanned: Option<usize>,
}

impl AutopsyReport {
    /// Builds an AutopsyReport and calculates the canonical BLAKE3 result digest.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        run_id: String,
        command: String,
        analyzer_version: String,
        duration_ms: Option<u64>,
        snapshots: Vec<SnapshotSummary>,
        change_set: Option<ChangeSetSummary>,
        impact: Option<ImpactSummary>,
        findings: Vec<FindingSummary>,
        evidence: Option<Vec<EvidenceSummary>>,
        coverage: CoverageSummary,
    ) -> Result<Self, ReportError> {
        let mut report = Self {
            schema_version: "0.0.1".to_string(),
            run: RunMetadata {
                run_id,
                command,
                analyzer_version,
                duration_ms,
                result_digest: String::new(),
            },
            snapshots,
            change_set,
            impact,
            findings,
            evidence,
            coverage,
            result_digest: String::new(),
        };

        report.compute_and_set_digest()?;
        Ok(report)
    }

    /// Computes and sets the BLAKE3 digest of the canonical representation.
    pub fn compute_and_set_digest(&mut self) -> Result<String, ReportError> {
        // Zero out digest fields for repeatable calculation
        self.run.result_digest.clear();
        self.result_digest.clear();

        // Sort findings and snapshots deterministically
        self.snapshots
            .sort_by(|a, b| a.snapshot_id.cmp(&b.snapshot_id));
        self.findings.sort_by(|a, b| a.id.cmp(&b.id));
        if let Some(ref mut evs) = self.evidence {
            evs.sort_by(|a, b| a.finding_id.cmp(&b.finding_id));
        }

        let canonical_bytes = serde_json::to_vec(self)?;
        let mut hasher = Hasher::new();
        hasher.update(b"autopsy-result-v0.0.1:");
        hasher.update(&canonical_bytes);
        let digest = hasher.finalize().to_hex().to_string();

        self.run.result_digest = digest.clone();
        self.result_digest = digest.clone();

        Ok(digest)
    }

    /// Converts the report into canonical indented JSON.
    pub fn to_canonical_json(&self) -> Result<String, ReportError> {
        let val = serde_json::to_value(self)?;
        let sorted_val = sort_json_value(&val);
        Ok(serde_json::to_string_pretty(&sorted_val)?)
    }

    /// Converts the report to a human-readable text presentation for terminal consumption.
    pub fn to_human_text(&self) -> String {
        let mut out = String::new();
        out.push_str(
            "================================================================================\n",
        );
        out.push_str(&format!(
            " CODE AUTOPSY VERIFICATION REPORT — v{}\n",
            self.run.analyzer_version
        ));
        out.push_str(
            "================================================================================\n",
        );
        out.push_str(&format!(" Command         : {}\n", self.run.command));
        out.push_str(&format!(" Run ID          : {}\n", self.run.run_id));
        if let Some(ms) = self.run.duration_ms {
            out.push_str(&format!(" Duration        : {} ms\n", ms));
        }
        out.push_str(&format!(" Result Digest   : {}\n", self.result_digest));
        out.push_str(&format!(
            " Coverage State  : {}\n",
            self.coverage.state.to_uppercase()
        ));
        if let Some(files) = self.coverage.files_scanned {
            out.push_str(&format!(" Files Scanned   : {}\n", files));
        }
        if !self.coverage.unsupported_constructs.is_empty() {
            out.push_str(&format!(
                " Unsupported     : {}\n",
                self.coverage.unsupported_constructs.join(", ")
            ));
        }
        out.push_str(
            "--------------------------------------------------------------------------------\n",
        );

        if !self.snapshots.is_empty() {
            out.push_str(" SNAPSHOTS:\n");
            for s in &self.snapshots {
                out.push_str(&format!(
                    "   • [{}] rev: {} (config: {}, files: {})\n",
                    s.snapshot_id, s.revision, s.config_hash, s.file_set_digest
                ));
            }
            out.push_str("--------------------------------------------------------------------------------\n");
        }

        if let Some(ref cs) = self.change_set {
            out.push_str(" CHANGE SET:\n");
            out.push_str(&format!(
                "   • Files changed   : {}\n",
                cs.file_deltas.len()
            ));
            out.push_str(&format!(
                "   • Symbols changed : {}\n",
                cs.symbol_deltas.len()
            ));
            out.push_str(&format!(
                "   • Contracts diff  : {}\n",
                cs.contract_deltas.len()
            ));
            out.push_str(&format!(
                "   • Edges delta     : {}\n",
                cs.edge_deltas.len()
            ));
            out.push_str("--------------------------------------------------------------------------------\n");
        }

        if let Some(ref imp) = self.impact {
            out.push_str(" IMPACT ASSESSMENT:\n");
            out.push_str(&format!(
                "   • Traversal Profile : {}\n",
                imp.traversal_profile
            ));
            out.push_str(&format!(
                "   • Impacted Entities : {} (truncated: {})\n",
                imp.impacted_entities.len(),
                imp.truncated
            ));
            // Ranked shortlist when requested; otherwise legacy head slice.
            let shown: &[String] = if imp.ranked_top.is_empty() {
                &imp.impacted_entities
            } else {
                &imp.ranked_top
            };
            for entity in shown.iter().take(10) {
                out.push_str(&format!("       -> {}\n", entity));
            }
            if shown.len() > 10 {
                out.push_str(&format!(
                    "       ... and {} more entities\n",
                    shown.len() - 10
                ));
            }
            if !imp.ranked_top.is_empty() && imp.total_impacted.unwrap_or(0) > imp.ranked_top.len()
            {
                out.push_str(&format!(
                    "       ... and {} more beyond top-{}\n",
                    imp.total_impacted.unwrap_or(0) - imp.ranked_top.len(),
                    imp.ranked_top.len()
                ));
            }
            out.push_str("--------------------------------------------------------------------------------\n");
        }

        out.push_str(&format!(" FINDINGS ({})\n", self.findings.len()));
        if self.findings.is_empty() {
            out.push_str("   No findings recorded. All invariants satisfied.\n");
        } else {
            for f in &self.findings {
                let badge = match f.status.to_lowercase().as_str() {
                    "pass" => "[ PASS ]",
                    "fail" => "[ FAIL ]",
                    _ => "[UNKNOWN]",
                };
                let sev = f.severity.to_uppercase();
                out.push_str(&format!(
                    "   {} [{}] {} — {}\n",
                    badge, sev, f.rule_id, f.message
                ));
                if !f.entities.is_empty() {
                    out.push_str(&format!(
                        "            Entities: {}\n",
                        f.entities.join(", ")
                    ));
                }
            }
        }

        if let Some(evs) = self.evidence.as_ref().filter(|e| !e.is_empty()) {
            out.push_str("--------------------------------------------------------------------------------\n");
            out.push_str(&format!(" EVIDENCE RECEIPTS ({})\n", evs.len()));
            for ev in evs {
                out.push_str(&format!(
                    "   • Finding: {} | Rule: {} | Digest: {}\n",
                    ev.finding_id, ev.rule_id, ev.evidence_digest
                ));
                for loc in &ev.locations {
                    let span = match (loc.start_line, loc.end_line) {
                        (Some(s), Some(e)) => format!(":{}-{}", s, e),
                        (Some(s), None) => format!(":{}", s),
                        _ => String::new(),
                    };
                    out.push_str(&format!("       Location: {}{}\n", loc.path, span));
                }
            }
        }

        out.push_str(
            "================================================================================\n",
        );
        out
    }

    /// Generates a SARIF v2.1.0 document conforming to OASIS SARIF specifications.
    pub fn to_sarif(&self) -> Result<String, ReportError> {
        let mut rules = Vec::new();
        let mut results = Vec::new();

        let mut rule_ids = std::collections::BTreeSet::new();
        for f in &self.findings {
            rule_ids.insert(f.rule_id.clone());
        }

        for rule_id in rule_ids {
            rules.push(serde_json::json!({
                "id": rule_id,
                "shortDescription": {
                    "text": format!("Code Autopsy invariant rule {}", rule_id)
                },
                "defaultConfiguration": {
                    "level": "error"
                }
            }));
        }

        for f in &self.findings {
            let level = match f.severity.to_lowercase().as_str() {
                "error" => "error",
                "warning" => "warning",
                _ => "note",
            };

            let locations = if let Some(ref evs) = self.evidence {
                evs.iter()
                    .filter(|e| e.finding_id == f.id)
                    .flat_map(|e| &e.locations)
                    .map(|loc| {
                        serde_json::json!({
                            "physicalLocation": {
                                "artifactLocation": {
                                    "uri": loc.path
                                },
                                "region": {
                                    "startLine": loc.start_line.unwrap_or(1),
                                    "endLine": loc.end_line.unwrap_or(loc.start_line.unwrap_or(1))
                                }
                            }
                        })
                    })
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };

            let mut result_obj = serde_json::json!({
                "ruleId": f.rule_id,
                "level": level,
                "message": {
                    "text": f.message
                }
            });

            if !locations.is_empty() {
                result_obj["locations"] = serde_json::Value::Array(locations);
            }

            results.push(result_obj);
        }

        let sarif = serde_json::json!({
            "version": "2.1.0",
            "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
            "runs": [
                {
                    "tool": {
                        "driver": {
                            "name": "Synevid",
                            "semanticVersion": self.run.analyzer_version,
                            "rules": rules
                        }
                    },
                    "results": results
                }
            ]
        });

        Ok(serde_json::to_string_pretty(&sarif)?)
    }
}

/// Helper to convert domain findings and evidence into report summaries.
pub fn convert_domain_findings(
    findings: &[Finding],
    evidence: &[EvidenceReceipt],
) -> (Vec<FindingSummary>, Vec<EvidenceSummary>) {
    let finding_summaries = findings
        .iter()
        .map(|f| FindingSummary {
            id: f.id.clone(),
            rule_id: f.rule_id.clone(),
            status: match f.status {
                autopsy_domain::FindingStatus::Pass => "pass".to_string(),
                autopsy_domain::FindingStatus::Fail => "fail".to_string(),
                autopsy_domain::FindingStatus::Unknown => "unknown".to_string(),
            },
            severity: match f.severity {
                Severity::Info => "info".to_string(),
                Severity::Warning => "warning".to_string(),
                Severity::Error => "error".to_string(),
            },
            message: f.message.clone(),
            entities: f.entities.clone(),
            coverage: match f.coverage {
                CoverageState::Verified => Some("verified".to_string()),
                CoverageState::Partial => Some("partial".to_string()),
                CoverageState::Unsupported => Some("unsupported".to_string()),
                CoverageState::Unknown => Some("unknown".to_string()),
            },
        })
        .collect();

    let evidence_summaries = evidence
        .iter()
        .map(|e| EvidenceSummary {
            finding_id: e.finding_id.clone(),
            rule_id: e.rule_id.clone(),
            locations: e
                .locations
                .iter()
                .map(|loc| LocationSummary {
                    path: loc.path.clone(),
                    start_line: Some(loc.start_line),
                    end_line: Some(loc.end_line),
                    symbol_id: loc.symbol_id.as_ref().map(|s| s.to_string()),
                })
                .collect(),
            paths: e
                .paths
                .iter()
                .map(|p| serde_json::to_value(p).unwrap_or_default())
                .collect(),
            deltas: e
                .deltas
                .iter()
                .map(|d| serde_json::to_value(d).unwrap_or_default())
                .collect(),
            evidence_digest: e.evidence_digest.clone(),
        })
        .collect();

    (finding_summaries, evidence_summaries)
}

/// Helper to convert semantic diff into ChangeSetSummary
pub fn convert_semantic_diff(diff: &SemanticDiff) -> ChangeSetSummary {
    ChangeSetSummary {
        before_snapshot_id: diff.before_snapshot_id.to_string(),
        after_snapshot_id: diff.after_snapshot_id.to_string(),
        file_deltas: diff
            .file_deltas
            .iter()
            .map(|f| serde_json::to_value(f).unwrap_or_default())
            .collect(),
        symbol_deltas: diff
            .symbol_deltas
            .iter()
            .map(|s| serde_json::to_value(s).unwrap_or_default())
            .collect(),
        contract_deltas: diff
            .contract_deltas
            .iter()
            .map(|c| serde_json::to_value(c).unwrap_or_default())
            .collect(),
        edge_deltas: diff
            .edge_deltas
            .iter()
            .map(|e| serde_json::to_value(e).unwrap_or_default())
            .collect(),
    }
}

/// Helper to convert impact result into ImpactSummary
pub fn convert_impact_result(impact: &ImpactResult) -> ImpactSummary {
    convert_impact_result_detail(impact, None, false)
}

/// Converts with a ranked top-k shortlist.
///
/// Ranking key per entity: shortest ranked-path length containing it
/// (seed paths sort first), then the path itself lexically, then the
/// entity id. Entities on no path sort last. The full
/// `impacted_entities` set is always preserved for evidence; `top_k`
/// only shapes the `ranked_top` presentation slice.
pub fn convert_impact_result_top_k(impact: &ImpactResult, top_k: Option<usize>) -> ImpactSummary {
    convert_impact_result_detail(impact, top_k, false)
}

/// Converts with optional summary mode (Tier 3.1) and top-k shortlist.
pub fn convert_impact_result_detail(
    impact: &ImpactResult,
    top_k: Option<usize>,
    summary_mode: bool,
) -> ImpactSummary {
    let total = impact.impacted_entities.len();
    let seed_str = impact
        .query
        .seed_symbols
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>()
        .join(", ");

    let likely_top: Vec<ImpactTierItem> = impact
        .likely_affected
        .iter()
        .take(5)
        .map(|s| {
            let meta = impact.entity_meta.get(s);
            ImpactTierItem {
                id: s.to_string(),
                grade: meta
                    .map(|m| m.grade.score())
                    .unwrap_or(EdgeGrade::Resolved.score()),
                hops: meta.map(|m| m.hops).unwrap_or(1),
                weakest_link: meta.and_then(|m| m.weakest_link.clone()),
            }
        })
        .collect();

    let possible_top: Vec<ImpactTierItem> = impact
        .possibly_affected
        .iter()
        .take(5)
        .map(|s| {
            let meta = impact.entity_meta.get(s);
            ImpactTierItem {
                id: s.to_string(),
                grade: meta.map(|m| m.grade.score()).unwrap_or(0),
                hops: meta.map(|m| m.hops).unwrap_or(1),
                weakest_link: meta.and_then(|m| m.weakest_link.clone()),
            }
        })
        .collect();

    let summary_tiers = ImpactSummaryTiers {
        seed: seed_str,
        counts: ImpactCounts {
            likely: impact.likely_affected.len(),
            possible: impact.possibly_affected.len(),
            total,
        },
        likely_top,
        possible_top,
        truncated: impact.truncated,
        impact_digest: impact.impact_digest.clone(),
        full_via: "--detail full".to_string(),
    };

    if summary_mode {
        let top_likely: Vec<String> = impact
            .likely_affected
            .iter()
            .take(5)
            .map(|s| s.to_string())
            .collect();
        let top_possible: Vec<String> = impact
            .possibly_affected
            .iter()
            .take(5)
            .map(|s| s.to_string())
            .collect();
        ImpactSummary {
            query: serde_json::json!({
                "seed_symbols": impact.query.seed_symbols.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                "direction": format!("{:?}", impact.query.direction),
            }),
            impacted_entities: top_likely.clone(),
            likely_affected: top_likely,
            possibly_affected: top_possible,
            ranked_top: Vec::new(),
            total_impacted: Some(total),
            summary: Some(summary_tiers),
            paths: Vec::new(),
            traversal_profile: impact.traversal_profile.clone(),
            truncated: impact.truncated,
        }
    } else {
        let ranked_top = match top_k {
            Some(k) => {
                let mut scored: Vec<(&autopsy_domain::SymbolId, usize, Vec<String>)> = impact
                    .impacted_entities
                    .iter()
                    .map(|e| {
                        let mut best: Option<(usize, Vec<String>)> = None;
                        for p in &impact.paths {
                            if p.contains(e) {
                                let path_strs: Vec<String> =
                                    p.iter().map(|s| s.to_string()).collect();
                                let cand = (p.len(), path_strs);
                                if best.as_ref().is_none_or(|b| cand < *b) {
                                    best = Some(cand);
                                }
                            }
                        }
                        match best {
                            Some((len, path)) => (e, len, path),
                            None => (e, usize::MAX, vec![e.to_string()]),
                        }
                    })
                    .collect();
                scored.sort_by(|a, b| (a.1, &a.2, a.0).cmp(&(b.1, &b.2, b.0)));
                scored
                    .into_iter()
                    .take(k)
                    .map(|(e, _, _)| e.to_string())
                    .collect()
            }
            None => Vec::new(),
        };
        ImpactSummary {
            query: serde_json::json!({
                "seed_symbols": impact.query.seed_symbols.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                "direction": format!("{:?}", impact.query.direction),
            }),
            impacted_entities: impact
                .impacted_entities
                .iter()
                .map(|s| s.to_string())
                .collect(),
            likely_affected: impact
                .likely_affected
                .iter()
                .map(|s| s.to_string())
                .collect(),
            possibly_affected: impact
                .possibly_affected
                .iter()
                .map(|s| s.to_string())
                .collect(),
            ranked_top,
            total_impacted: Some(total),
            summary: Some(summary_tiers),
            paths: impact
                .paths
                .iter()
                .map(|p| serde_json::to_value(p).unwrap_or_default())
                .collect(),
            traversal_profile: impact.traversal_profile.clone(),
            truncated: impact.truncated,
        }
    }
}

/// Sorts JSON object keys recursively to produce deterministic canonical JSON output.
fn sort_json_value(val: &serde_json::Value) -> serde_json::Value {
    match val {
        serde_json::Value::Object(map) => {
            let mut sorted = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k.clone(), sort_json_value(v));
            }
            serde_json::to_value(sorted).unwrap()
        }
        serde_json::Value::Array(arr) => {
            let sorted_arr = arr.iter().map(sort_json_value).collect();
            serde_json::Value::Array(sorted_arr)
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use autopsy_domain::SymbolId;
    use autopsy_impact::{ImpactDirection, ImpactProfile, ImpactQuery};

    #[test]
    fn test_report_canonical_json_and_digest_determinism() {
        let findings = vec![FindingSummary {
            id: "f-1".to_string(),
            rule_id: "no-circular-deps".to_string(),
            status: "fail".to_string(),
            severity: "error".to_string(),
            message: "Detected circular dependency".to_string(),
            entities: vec!["modA".to_string(), "modB".to_string()],
            coverage: Some("verified".to_string()),
        }];

        let coverage = CoverageSummary {
            state: "verified".to_string(),
            unsupported_constructs: vec![],
            files_scanned: Some(42),
        };

        let report1 = AutopsyReport::new(
            "run-1".to_string(),
            "verify".to_string(),
            "0.0.1".to_string(),
            Some(123),
            vec![SnapshotSummary {
                snapshot_id: "snap-1".to_string(),
                revision: "rev-1".to_string(),
                config_hash: "cfg-1".to_string(),
                file_set_digest: "files-1".to_string(),
            }],
            None,
            None,
            findings.clone(),
            None,
            coverage.clone(),
        )
        .unwrap();

        let report2 = AutopsyReport::new(
            "run-1".to_string(),
            "verify".to_string(),
            "0.0.1".to_string(),
            Some(123),
            vec![SnapshotSummary {
                snapshot_id: "snap-1".to_string(),
                revision: "rev-1".to_string(),
                config_hash: "cfg-1".to_string(),
                file_set_digest: "files-1".to_string(),
            }],
            None,
            None,
            findings,
            None,
            coverage,
        )
        .unwrap();

        assert_eq!(report1.result_digest, report2.result_digest);
        let json1 = report1.to_canonical_json().unwrap();
        let json2 = report2.to_canonical_json().unwrap();
        assert_eq!(json1, json2);

        // Verify JSON contains expected root fields
        let val: serde_json::Value = serde_json::from_str(&json1).unwrap();
        assert_eq!(val["schema_version"], "0.0.1");
        assert_eq!(val["run"]["command"], "verify");
        assert_eq!(val["findings"][0]["status"], "fail");
    }

    #[test]
    fn test_report_human_text_and_sarif() {
        let findings = vec![FindingSummary {
            id: "f-1".to_string(),
            rule_id: "layering".to_string(),
            status: "fail".to_string(),
            severity: "error".to_string(),
            message: "UI cannot import DB directly".to_string(),
            entities: vec!["ui".to_string(), "db".to_string()],
            coverage: Some("verified".to_string()),
        }];

        let evidence = vec![EvidenceSummary {
            finding_id: "f-1".to_string(),
            rule_id: "layering".to_string(),
            locations: vec![LocationSummary {
                path: "src/ui.ts".to_string(),
                start_line: Some(10),
                end_line: Some(12),
                symbol_id: Some("sym-1".to_string()),
            }],
            paths: vec![],
            deltas: vec![],
            evidence_digest: "blake3-ev-1".to_string(),
        }];

        let coverage = CoverageSummary {
            state: "verified".to_string(),
            unsupported_constructs: vec![],
            files_scanned: Some(10),
        };

        let report = AutopsyReport::new(
            "run-test".to_string(),
            "verify".to_string(),
            "0.0.1".to_string(),
            Some(50),
            vec![],
            None,
            None,
            findings,
            Some(evidence),
            coverage,
        )
        .unwrap();

        let human = report.to_human_text();
        assert!(human.contains("CODE AUTOPSY VERIFICATION REPORT"));
        assert!(human.contains("[ FAIL ] [ERROR] layering — UI cannot import DB directly"));
        assert!(human.contains("src/ui.ts:10-12"));

        let sarif = report.to_sarif().unwrap();
        let sarif_val: serde_json::Value = serde_json::from_str(&sarif).unwrap();
        assert_eq!(sarif_val["version"], "2.1.0");
        assert_eq!(sarif_val["runs"][0]["tool"]["driver"]["name"], "Synevid");
        assert_eq!(sarif_val["runs"][0]["results"][0]["ruleId"], "layering");
        assert_eq!(
            sarif_val["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["artifactLocation"]
                ["uri"],
            "src/ui.ts"
        );
    }

    fn test_impact_result(seed: &str, entities: &[&str], paths: &[Vec<&str>]) -> ImpactResult {
        ImpactResult {
            query: ImpactQuery {
                seed_symbols: vec![SymbolId::new(seed)],
                direction: ImpactDirection::Backward,
                profile: ImpactProfile::default(),
            },
            impacted_entities: entities.iter().map(|e| SymbolId::new(*e)).collect(),
            likely_affected: entities.iter().map(|e| SymbolId::new(*e)).collect(),
            possibly_affected: Vec::new(),
            entity_meta: std::collections::BTreeMap::new(),
            paths: paths
                .iter()
                .map(|p| p.iter().map(|s| SymbolId::new(*s)).collect())
                .collect(),
            traversal_profile: "default".to_string(),
            truncated: false,
            impact_digest: "digest".to_string(),
        }
    }

    #[test]
    fn test_summary_mode_token_reduction() {
        let impact = test_impact_result(
            "seed",
            &["seed", "a", "b", "c", "d", "e", "f"],
            &[vec!["seed", "a"]],
        );
        let summary = convert_impact_result_detail(&impact, None, true);
        assert_eq!(summary.impacted_entities.len(), 5);
        assert_eq!(summary.paths.len(), 0);
        assert!(summary.summary.is_some());
        let tiers = summary.summary.unwrap();
        assert_eq!(tiers.counts.likely, 7);
        assert_eq!(tiers.likely_top.len(), 5);
        assert_eq!(tiers.counts.total, 7);
        assert_eq!(tiers.full_via, "--detail full");
        assert_eq!(tiers.impact_digest, "digest");
    }

    #[test]
    fn test_top_k_ranking_by_shortest_path() {
        // seed <- mid (len 2) <- far (len 3); orphan on no path.
        let impact = test_impact_result(
            "seed",
            &["seed", "mid", "far", "orphan"],
            &[
                vec!["seed"],
                vec!["seed", "mid"],
                vec!["seed", "mid", "far"],
            ],
        );

        let full = convert_impact_result(&impact);
        assert!(full.ranked_top.is_empty(), "no shortlist without top-k");
        assert_eq!(full.total_impacted, Some(4));
        assert_eq!(full.impacted_entities.len(), 4);

        let top2 = convert_impact_result_top_k(&impact, Some(2));
        assert_eq!(top2.ranked_top, vec!["seed".to_string(), "mid".to_string()]);
        assert_eq!(top2.total_impacted, Some(4));
        // Full evidence set preserved alongside the shortlist.
        assert_eq!(top2.impacted_entities.len(), 4);

        // Deterministic across repeated conversion.
        let again = convert_impact_result_top_k(&impact, Some(2));
        assert_eq!(top2.ranked_top, again.ranked_top);
    }

    #[test]
    fn test_human_text_and_sarif_edge_cases() {
        let ranked_top: Vec<String> = (0..12).map(|i| format!("sym::{i}")).collect();
        let impact = ImpactSummary {
            query: serde_json::json!({"seed_symbols": ["sym::0"]}),
            impacted_entities: ranked_top.clone(),
            likely_affected: Vec::new(),
            possibly_affected: Vec::new(),
            ranked_top,
            total_impacted: Some(15),
            summary: None,
            paths: Vec::new(),
            traversal_profile: "default".to_string(),
            truncated: false,
        };
        let findings = vec![
            FindingSummary {
                id: "f-warn".to_string(),
                rule_id: "r-warn".to_string(),
                status: "unknown".to_string(),
                severity: "warning".to_string(),
                message: "warn msg".to_string(),
                entities: vec![],
                coverage: Some("unknown".to_string()),
            },
            FindingSummary {
                id: "f-info".to_string(),
                rule_id: "r-info".to_string(),
                status: "pass".to_string(),
                severity: "info".to_string(),
                message: "info msg".to_string(),
                entities: vec![],
                coverage: None,
            },
        ];
        let evidence = vec![EvidenceSummary {
            finding_id: "f-warn".to_string(),
            rule_id: "r-warn".to_string(),
            locations: vec![
                LocationSummary {
                    path: "src/a.ts".to_string(),
                    start_line: Some(7),
                    end_line: None,
                    symbol_id: None,
                },
                LocationSummary {
                    path: "src/b.ts".to_string(),
                    start_line: None,
                    end_line: None,
                    symbol_id: None,
                },
            ],
            paths: vec![],
            deltas: vec![],
            evidence_digest: "d".to_string(),
        }];
        let coverage = CoverageSummary {
            state: "partial".to_string(),
            unsupported_constructs: vec!["eval".to_string()],
            files_scanned: Some(3),
        };
        let report = AutopsyReport::new(
            "run-e".to_string(),
            "verify".to_string(),
            "0.0.1".to_string(),
            None,
            vec![],
            None,
            Some(impact),
            findings.clone(),
            Some(evidence),
            coverage.clone(),
        )
        .unwrap();

        let text = report.to_human_text();
        assert!(text.contains("Unsupported     : eval"));
        assert!(text.contains("... and 2 more entities"));
        assert!(text.contains("... and 3 more beyond top-12"));
        assert!(text.contains("Location: src/a.ts:7"));
        assert!(text.contains("Location: src/b.ts\n"));

        let sarif_val: serde_json::Value =
            serde_json::from_str(&report.to_sarif().unwrap()).unwrap();
        let results = sarif_val["runs"][0]["results"].as_array().unwrap();
        assert!(results.iter().any(|r| r["level"] == "warning"));
        assert!(results.iter().any(|r| r["level"] == "note"));

        // Report with evidence: None exercises the empty locations branch in to_sarif
        let no_ev = AutopsyReport::new(
            "run-ne".to_string(),
            "verify".to_string(),
            "0.0.1".to_string(),
            None,
            vec![],
            None,
            None,
            findings,
            None,
            coverage,
        )
        .unwrap();
        let sarif_ne: serde_json::Value = serde_json::from_str(&no_ev.to_sarif().unwrap()).unwrap();
        assert!(sarif_ne["runs"][0]["results"][0].get("locations").is_none());
    }

    #[test]
    fn test_convert_domain_findings_and_semantic_diff() {
        use autopsy_diff::{
            ChangedFrontier, ContractDelta, DiffSummary, EdgeDelta, FileDelta, SymbolDelta,
        };
        use autopsy_domain::{
            Contract, Edge, EdgeKind, FindingStatus, SnapshotId, SourceLocation, Symbol, Visibility,
        };

        let mk_finding =
            |id: &str, status: FindingStatus, sev: Severity, cov: CoverageState| Finding {
                id: id.to_string(),
                rule_id: "rule".to_string(),
                status,
                severity: sev,
                message: "msg".to_string(),
                entities: vec!["e".to_string()],
                coverage: cov,
            };
        let findings = vec![
            mk_finding(
                "f1",
                FindingStatus::Fail,
                Severity::Info,
                CoverageState::Partial,
            ),
            mk_finding(
                "f2",
                FindingStatus::Pass,
                Severity::Warning,
                CoverageState::Unsupported,
            ),
            mk_finding(
                "f3",
                FindingStatus::Unknown,
                Severity::Error,
                CoverageState::Unknown,
            ),
        ];
        let evidence = vec![EvidenceReceipt {
            finding_id: "f1".to_string(),
            rule_id: "rule".to_string(),
            snapshots: vec![SnapshotId::new("s1")],
            analyzer_version: "0.0.1".to_string(),
            locations: vec![SourceLocation {
                path: "src/x.ts".to_string(),
                start_line: 1,
                end_line: 2,
                start_col: None,
                end_col: None,
                symbol_id: Some(SymbolId::new("sym::x")),
            }],
            paths: vec![vec!["a".to_string()]],
            deltas: vec!["d".to_string()],
            evidence_digest: "evd".to_string(),
        }];
        let (fs, es) = convert_domain_findings(&findings, &evidence);
        assert_eq!(fs.len(), 3);
        assert_eq!(fs[0].status, "fail");
        assert_eq!(fs[0].severity, "info");
        assert_eq!(fs[0].coverage.as_deref(), Some("partial"));
        assert_eq!(fs[1].severity, "warning");
        assert_eq!(fs[1].coverage.as_deref(), Some("unsupported"));
        assert_eq!(fs[2].coverage.as_deref(), Some("unknown"));
        assert_eq!(es[0].locations[0].symbol_id.as_deref(), Some("sym::x"));
        assert_eq!(es[0].paths.len(), 1);
        assert_eq!(es[0].deltas.len(), 1);

        let sym = Symbol {
            stable_id: SymbolId::new("sym::s"),
            language_id: "ts".to_string(),
            kind: "fn".to_string(),
            qualified_name: "s".to_string(),
            range: None,
            normalized_signature: None,
            visibility: Visibility::Public,
        };
        let diff = SemanticDiff {
            before_snapshot_id: SnapshotId::new("s1"),
            after_snapshot_id: SnapshotId::new("s2"),
            file_deltas: vec![FileDelta::Added {
                path: "a.ts".to_string(),
                content_hash: "h".to_string(),
                language: "ts".to_string(),
            }],
            symbol_deltas: vec![SymbolDelta::Added { symbol: sym }],
            contract_deltas: vec![ContractDelta::Added {
                contract: Contract {
                    owner: SymbolId::new("sym::s"),
                    visibility: Visibility::Public,
                    inputs: vec![],
                    output: None,
                    effects: vec![],
                },
            }],
            edge_deltas: vec![EdgeDelta::Added {
                edge: Edge {
                    source: SymbolId::new("a"),
                    target: SymbolId::new("b"),
                    kind: EdgeKind::Calls,
                    coverage: CoverageState::Verified,
                    location: None,
                    provenance: "p".to_string(),
                },
            }],
            frontier: ChangedFrontier {
                direct_symbols: Default::default(),
                impacted_boundary: Default::default(),
                affected_files: Default::default(),
            },
            summary: DiffSummary::default(),
            diff_digest: "dd".to_string(),
        };
        let cs = convert_semantic_diff(&diff);
        assert_eq!(cs.file_deltas.len(), 1);
        assert_eq!(cs.symbol_deltas.len(), 1);
        assert_eq!(cs.contract_deltas.len(), 1);
        assert_eq!(cs.edge_deltas.len(), 1);
    }

    #[test]
    fn test_convert_impact_result_possibly_affected() {
        let mut impact = test_impact_result("seed", &["seed", "poss"], &[]);
        impact.likely_affected = vec![SymbolId::new("seed")];
        impact.possibly_affected = vec![SymbolId::new("poss")];

        let summary_mode = convert_impact_result_detail(&impact, None, true);
        assert_eq!(summary_mode.possibly_affected, vec!["poss".to_string()]);
        let tiers = summary_mode.summary.unwrap();
        assert_eq!(tiers.possible_top.len(), 1);
        assert_eq!(tiers.possible_top[0].id, "poss");
        assert_eq!(tiers.possible_top[0].grade, 0);

        let full = convert_impact_result(&impact);
        assert_eq!(full.possibly_affected, vec!["poss".to_string()]);
    }
}
