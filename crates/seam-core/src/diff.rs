//! Seam diff engine: match producers against consumers across boundaries and
//! emit structured mismatches with file:line on both sides. Also implements
//! trace_seam, find_dead_contracts, and seam_map.

use crate::ir::*;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Check if a file path indicates a shared type package.
/// Common patterns: packages/shared, shared/, common/, types/, @shared/
fn is_shared_type_file(file: &str) -> bool {
    let path = file.replace('\\', "/");
    path.contains("/shared/")
        || path.contains("/packages/shared/")
        || path.contains("/common/")
        || path.contains("/types/")
        || path.contains("/@shared/")
        || path.starts_with("shared/")
        || path.starts_with("packages/shared/")
        || path.starts_with("common/")
        || path.starts_with("types/")
        || path.starts_with("@shared/")
}

fn ref_sort_key(r: &Option<NodeRef>) -> (&str, u32, &str) {
    match r {
        Some(n) => (n.file.as_str(), n.line, n.name.as_str()),
        None => ("", 0, ""),
    }
}

fn primary_location(m: &Mismatch) -> (&str, u32) {
    if let Some(c) = &m.consumer {
        (c.file.as_str(), c.line)
    } else if let Some(p) = &m.producer {
        (p.file.as_str(), p.line)
    } else {
        ("", 0)
    }
}

/// Pick the first key of a name-keyed map that satisfies `pred`, in
/// lexicographic order. `HashMap` iteration order is randomized per process, so
/// scanning `keys()` directly would let the chosen interface (and therefore the
/// emitted mismatches) change between runs of the same input.
fn first_matching_key<V>(
    map: &HashMap<String, V>,
    mut pred: impl FnMut(&str) -> bool,
) -> Option<&str> {
    let mut keys: Vec<&str> = map.keys().map(String::as_str).filter(|k| pred(k)).collect();
    keys.sort_unstable();
    keys.first().copied()
}

/// Deterministic full ordering key for mismatches: severity (errors first),
/// kind, primary file/line, message, then both node refs.
fn compare_mismatches(a: &Mismatch, b: &Mismatch) -> std::cmp::Ordering {
    b.severity
        .cmp(&a.severity)
        .then_with(|| a.kind.as_str().cmp(b.kind.as_str()))
        .then_with(|| primary_location(a).cmp(&primary_location(b)))
        .then_with(|| a.message.cmp(&b.message))
        .then_with(|| ref_sort_key(&a.producer).cmp(&ref_sort_key(&b.producer)))
        .then_with(|| ref_sort_key(&a.consumer).cmp(&ref_sort_key(&b.consumer)))
}

/// Run all boundary checks over canonical IR nodes. Deterministic: input is
/// sorted by node id first, and the output is sorted errors-first, then by
/// kind/file — identical input always yields byte-identical output.
pub fn verify(nodes: &[ContractNode]) -> Vec<Mismatch> {
    let mut sorted: Vec<ContractNode> = nodes.to_vec();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    let nodes: &[ContractNode] = &sorted;
    let mut out = Vec::new();
    check_routes(nodes, &mut out);
    check_shared_types(nodes, &mut out);
    check_fields(nodes, &mut out);
    check_columns(nodes, &mut out);
    check_env(nodes, &mut out);
    check_response_shapes(nodes, &mut out);
    out.sort_by(compare_mismatches);
    out
}

fn path_matches_prefix(file: &str, prefix: &str) -> bool {
    let p = prefix.trim_start_matches('/').trim_end_matches('/');
    if p.is_empty() {
        return true;
    }
    file == p
        || file
            .strip_prefix(p)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub fn severity_filter(mismatches: Vec<Mismatch>, severity: Option<&str>) -> Vec<Mismatch> {
    match severity.map(|s| s.to_lowercase()) {
        Some(s) if s == "error" => mismatches
            .into_iter()
            .filter(|m| m.severity == Severity::Error)
            .collect(),
        Some(s) if s == "warning" => mismatches
            .into_iter()
            .filter(|m| m.severity == Severity::Warning)
            .collect(),
        _ => mismatches,
    }
}

pub fn path_filter(mismatches: Vec<Mismatch>, paths: &[String]) -> Vec<Mismatch> {
    if paths.is_empty() {
        return mismatches;
    }
    mismatches
        .into_iter()
        .filter(|m| {
            let touched = |r: &Option<NodeRef>| {
                r.as_ref()
                    .map(|r| paths.iter().any(|p| path_matches_prefix(&r.file, p)))
                    .unwrap_or(false)
            };
            touched(&m.producer) || touched(&m.consumer)
        })
        .collect()
}

fn check_routes(nodes: &[ContractNode], out: &mut Vec<Mismatch>) {
    let routes: Vec<&ContractNode> = nodes.iter().filter(|n| n.kind == NodeKind::Route).collect();
    for c in nodes.iter().filter(|n| n.kind == NodeKind::FetchCall) {
        let Some((m, p)) = c.name.split_once(' ') else {
            continue;
        };
        let csegs = normalize_route_path(p);
        let matched = routes.iter().any(|r| {
            let Some((rm, rp)) = r.name.split_once(' ') else {
                return false;
            };
            rm.eq_ignore_ascii_case(m) && route_path_matches(&normalize_route_path(rp), &csegs)
        });
        if !matched {
            out.push(Mismatch {
                kind: MismatchKind::MissingEndpoint,
                severity: Severity::Error,
                message: format!("{m} {p} targets no backend route"),
                producer: None,
                consumer: Some(c.node_ref()),
            });
        }
    }
}

fn check_fields(nodes: &[ContractNode], out: &mut Vec<Mismatch>) {
    let structs: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::JsonField && !n.name.contains('.'))
        .collect();
    let producer_fields: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::JsonField
                && matches!(n.lang.as_str(), "rust" | "python" | "go")
                && n.name.contains('.')
        })
        .collect();
    // Prisma columns are also producers for field matching (snake_case -> camelCase)
    let prisma_columns: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Column && n.lang == "prisma" && n.shape == "present")
        .collect();
    // Protobuf messages/fields are cross-format producers for runtime schemas
    // (Zod/Valibot) and other wire consumers, matched across naming styles.
    let proto_structs: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::JsonField
                && n.lang == "proto"
                && !n.name.contains('.')
                && n.shape == "message"
        })
        .collect();
    let proto_fields: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::JsonField
                && n.lang == "proto"
                && n.name.contains('.')
                && n.detail != "enum_value"
        })
        .collect();
    let proto_enums: HashSet<&str> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::JsonField
                && n.lang == "proto"
                && !n.name.contains('.')
                && n.shape == "enum"
        })
        .map(|n| n.name.as_str())
        .collect();
    let proto_messages: HashSet<&str> = proto_structs.iter().map(|n| n.name.as_str()).collect();
    let runtime_schemas: HashSet<&str> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::JsonField
                && !n.name.contains('.')
                && matches!(n.shape.as_str(), "zod" | "valibot")
        })
        .map(|n| n.name.as_str())
        .collect();

    // Collect interface names that have shared type definitions - these are validated by check_shared_types
    let shared_type_interfaces: HashSet<String> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::JsonField && !n.name.contains('.') && is_shared_type_file(&n.file)
        })
        .map(|n| n.name.clone())
        .collect();

    let consumer_fields: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::JsonField
                && (n.lang == "ts" || n.lang == "js")
                && n.name.contains('.')
                && !is_shared_type_file(&n.file)
        })
        .collect();

    for cf in &consumer_fields {
        let Some((sname, _field)) = cf.name.split_once('.') else {
            continue;
        };
        // Skip if this interface has a shared type definition (validated by check_shared_types)
        // Also skip if interface name matches a shared type name with/without "Response" suffix
        let sname_lower = sname.to_lowercase();
        let is_shared = shared_type_interfaces.iter().any(|st| {
            let st_lower = st.to_lowercase();
            st_lower == sname_lower
                || st_lower.strip_suffix("response").unwrap_or(&st_lower) == sname_lower
                || sname_lower.strip_suffix("response").unwrap_or(&sname_lower) == st_lower
        });
        if is_shared {
            continue;
        }
        let Some((sname, field)) = cf.name.split_once('.') else {
            continue;
        };
        // First try to match against backend struct fields (rust/python/go).
        // Canonical name matching treats snake_case, camelCase, and PascalCase
        // as equivalent struct names while keeping field names exact.
        let sname_canonical = canonical_name(sname);
        let backend_struct = structs.iter().find(|s| {
            matches!(s.lang.as_str(), "rust" | "python" | "go")
                && canonical_name(&s.name) == sname_canonical
        });
        let prod = producer_fields.iter().find(|f| {
            let f_field = f.name.split_once('.').map(|(_, w)| w);
            let shape_matches = backend_struct.map_or_else(
                || canonical_name(&f.shape) == sname_canonical,
                |s| f.shape == s.name,
            );
            shape_matches && f_field == Some(field)
        });
        if let Some(p) = prod {
            // Found match in backend struct fields - compare types
            let a = CanonicalType::from_lang(&p.lang, &p.detail);
            let b = CanonicalType::from_lang(&cf.lang, &cf.detail);
            let backend_null = Nullability::from_type_annotation(&p.lang, &p.detail);
            let frontend_null = Nullability::from_type_annotation(&cf.lang, &cf.detail);
            let nullability_issue =
                NullabilitySeverity::from_nullability(backend_null, frontend_null);
            if a != CanonicalType::Unknown && b != CanonicalType::Unknown && a != b {
                let severity = nullability_issue
                    .map(|s| match s {
                        NullabilitySeverity::Breaking => Severity::Error,
                        NullabilitySeverity::Warning => Severity::Warning,
                    })
                    .unwrap_or(Severity::Warning);
                out.push(Mismatch {
                    kind: MismatchKind::TypeMismatch,
                    severity,
                    message: format!(
                        "`{}` type drift: backend `{}` vs frontend `{}`",
                        cf.name, p.detail, cf.detail
                    ),
                    producer: Some(p.node_ref()),
                    consumer: Some(cf.node_ref()),
                });
            } else if let Some(severity_enum) = nullability_issue {
                let severity = match severity_enum {
                    NullabilitySeverity::Breaking => Severity::Error,
                    NullabilitySeverity::Warning => Severity::Warning,
                };
                out.push(Mismatch {
                    kind: MismatchKind::TypeMismatch,
                    severity,
                    message: format!(
                        "`{}` nullability drift: backend `{}` vs frontend `{}`",
                        cf.name, p.detail, cf.detail
                    ),
                    producer: Some(p.node_ref()),
                    consumer: Some(cf.node_ref()),
                });
            }
            continue; // matched, no need to check Prisma
        }

        // No Rust/Python/Go struct matched: try a Protobuf message producer.
        // A runtime schema such as `OrderSchema` maps to message `Order`.
        if backend_struct.is_none() {
            let proto_struct = proto_structs
                .iter()
                .find(|s| schema_name_matches(&s.name, sname));
            if let Some(pstruct) = proto_struct {
                let prod = proto_fields.iter().find(|f| {
                    f.shape == pstruct.name
                        && f.name
                            .split_once('.')
                            .is_some_and(|(_, w)| field_names_match(w, field))
                });
                if let Some(p) = prod {
                    let a = canonical_proto_type(&p.detail, &proto_enums, &proto_messages);
                    let b = CanonicalType::from_lang(&cf.lang, &cf.detail);
                    let backend_null = Nullability::from_type_annotation(&p.lang, &p.detail);
                    let frontend_null = Nullability::from_type_annotation(&cf.lang, &cf.detail);
                    let nullability_issue =
                        NullabilitySeverity::from_nullability(backend_null, frontend_null);
                    if a != CanonicalType::Unknown && b != CanonicalType::Unknown && a != b {
                        let severity = nullability_issue
                            .map(|s| match s {
                                NullabilitySeverity::Breaking => Severity::Error,
                                NullabilitySeverity::Warning => Severity::Warning,
                            })
                            .unwrap_or(Severity::Warning);
                        out.push(Mismatch {
                            kind: MismatchKind::TypeMismatch,
                            severity,
                            message: format!(
                                "`{}` type drift: protobuf `{}` vs frontend `{}`",
                                cf.name, p.detail, cf.detail
                            ),
                            producer: Some(p.node_ref()),
                            consumer: Some(cf.node_ref()),
                        });
                    } else if let Some(severity_enum) = nullability_issue {
                        let severity = match severity_enum {
                            NullabilitySeverity::Breaking => Severity::Error,
                            NullabilitySeverity::Warning => Severity::Warning,
                        };
                        out.push(Mismatch {
                            kind: MismatchKind::TypeMismatch,
                            severity,
                            message: format!(
                                "`{}` nullability drift: protobuf `{}` vs frontend `{}`",
                                cf.name, p.detail, cf.detail
                            ),
                            producer: Some(p.node_ref()),
                            consumer: Some(cf.node_ref()),
                        });
                    }
                } else if Nullability::from_type_annotation(&cf.lang, &cf.detail)
                    != Nullability::Optional
                {
                    out.push(Mismatch {
                        kind: MismatchKind::FieldRemoved,
                        severity: Severity::Error,
                        message: format!(
                            "`{}` field `{field}` has no matching field in Protobuf message `{}`",
                            cf.name, pstruct.name
                        ),
                        producer: Some(pstruct.node_ref()),
                        consumer: Some(cf.node_ref()),
                    });
                }
                continue;
            }
        }

        // No match in backend struct fields - try Prisma columns (snake_case <-> camelCase)
        // Prisma table name (from @@map or lowercased model) should match TypeScript interface name
        // e.g., Prisma model User @@map("users") -> table "users", column "users.avatar_url"
        // TypeScript interface "User" -> field "User.avatarUrl"
        let prisma_match = prisma_columns.iter().find(|pc| {
            let Some((table, col)) = pc.name.split_once('.') else {
                return false;
            };
            // Match table name to interface name (case-insensitive, pluralization handling)
            // users -> User, categories -> Category, addresses -> Address, etc.
            if !table_name_matches_interface(table, sname) {
                return false;
            }
            // Match column name to field name with case conversion
            field_names_match(col, field)
        });
        match prisma_match {
            None => {
                // Runtime validator schemas (Zod/Valibot) with no corresponding
                // backend/proto schema are local frontend contracts, not drift.
                if backend_struct.is_none() && runtime_schemas.contains(sname) {
                    continue;
                }
                // No match in backend struct or Prisma - report error
                // Use backend struct as producer ref if available, else first Prisma column for table
                let producer_ref = backend_struct.map(|s| s.node_ref()).or_else(|| {
                    prisma_columns
                        .iter()
                        .find(|pc| {
                            let Some((table, _)) = pc.name.split_once('.') else {
                                return false;
                            };
                            table_name_matches_interface(table, sname)
                        })
                        .map(|pc| pc.node_ref())
                });
                out.push(Mismatch {
                    kind: MismatchKind::FieldRemoved,
                    severity: Severity::Error,
                    message: format!(
                        "`{}` field `{field}` has no matching field in backend struct `{sname}` or Prisma schema",
                        cf.name
                    ),
                    producer: producer_ref,
                    consumer: Some(cf.node_ref()),
                });
            }
            Some(pc) => {
                // Type check against Prisma column
                let a = CanonicalType::from_lang("prisma", &pc.detail);
                let b = CanonicalType::from_lang(&cf.lang, &cf.detail);
                let backend_null = Nullability::from_type_annotation("prisma", &pc.detail);
                let frontend_null = Nullability::from_type_annotation(&cf.lang, &cf.detail);
                let nullability_issue =
                    NullabilitySeverity::from_nullability(backend_null, frontend_null);
                if a != CanonicalType::Unknown && b != CanonicalType::Unknown && a != b {
                    let severity = nullability_issue
                        .map(|s| match s {
                            NullabilitySeverity::Breaking => Severity::Error,
                            NullabilitySeverity::Warning => Severity::Warning,
                        })
                        .unwrap_or(Severity::Warning);
                    out.push(Mismatch {
                        kind: MismatchKind::TypeMismatch,
                        severity,
                        message: format!(
                            "`{}` type drift: Prisma `{}` vs frontend `{}`",
                            cf.name, pc.detail, cf.detail
                        ),
                        producer: Some(pc.node_ref()),
                        consumer: Some(cf.node_ref()),
                    });
                } else if let Some(severity_enum) = nullability_issue {
                    let severity = match severity_enum {
                        NullabilitySeverity::Breaking => Severity::Error,
                        NullabilitySeverity::Warning => Severity::Warning,
                    };
                    out.push(Mismatch {
                        kind: MismatchKind::TypeMismatch,
                        severity,
                        message: format!(
                            "`{}` nullability drift: Prisma `{}` vs frontend `{}`",
                            cf.name, pc.detail, cf.detail
                        ),
                        producer: Some(pc.node_ref()),
                        consumer: Some(cf.node_ref()),
                    });
                }
            }
        }
    }
}

/// Check shared type definitions against both backend structs and frontend interfaces.
/// Shared types are the source of truth in a monorepo - both backend and frontend must conform.
fn check_shared_types(nodes: &[ContractNode], out: &mut Vec<Mismatch>) {
    // Find shared type definitions (JsonField nodes from shared package files)
    let shared_structs: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::JsonField && !n.name.contains('.') && is_shared_type_file(&n.file)
        })
        .collect();
    let shared_fields: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::JsonField && n.name.contains('.') && is_shared_type_file(&n.file)
        })
        .collect();

    if shared_structs.is_empty() {
        return; // no shared types to validate against
    }

    // Backend producer fields (rust/python/go)
    let producer_fields: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::JsonField
                && matches!(n.lang.as_str(), "rust" | "python" | "go")
                && n.name.contains('.')
        })
        .collect();

    // Frontend consumer fields (ts/js) - exclude shared type files
    let consumer_fields: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::JsonField
                && (n.lang == "ts" || n.lang == "js")
                && n.name.contains('.')
                && !is_shared_type_file(&n.file)
        })
        .collect();

    // Group shared fields by struct name
    let mut shared_fields_by_struct: HashMap<String, Vec<&ContractNode>> = HashMap::new();
    for sf in &shared_fields {
        shared_fields_by_struct
            .entry(sf.shape.clone())
            .or_default()
            .push(sf);
    }

    // Group producer fields by struct name
    let mut producer_fields_by_struct: HashMap<String, Vec<&ContractNode>> = HashMap::new();
    for pf in &producer_fields {
        producer_fields_by_struct
            .entry(pf.shape.clone())
            .or_default()
            .push(pf);
    }

    // Group consumer fields by interface name
    let mut consumer_fields_by_iface: HashMap<String, Vec<&ContractNode>> = HashMap::new();
    for cf in &consumer_fields {
        consumer_fields_by_iface
            .entry(cf.shape.clone())
            .or_default()
            .push(cf);
    }

    // For each shared type struct, validate against backend and frontend
    for shared_struct in &shared_structs {
        let struct_name = &shared_struct.name;
        let Some(shared_fields_for_struct) = shared_fields_by_struct.get(struct_name) else {
            continue;
        };

        // Find matching backend struct (by name)
        let backend_match = producer_fields_by_struct.get(struct_name);
        // Find matching frontend interface (by name or heuristic)
        let frontend_match = consumer_fields_by_iface.get(struct_name).or_else(|| {
            first_matching_key(&consumer_fields_by_iface, |k| {
                let k_lower = k.to_lowercase();
                let s_lower = struct_name.to_lowercase();
                if k_lower.is_empty() || s_lower.is_empty() {
                    return false;
                }
                k_lower == s_lower
                    || k_lower.strip_suffix("response").unwrap_or(&k_lower) == s_lower
                    || s_lower.strip_suffix("response").unwrap_or(&s_lower) == k_lower
            })
            .and_then(|k| consumer_fields_by_iface.get(k))
        });

        // Validate backend against shared type
        if let Some(producer_fields_for_struct) = backend_match {
            for sf in shared_fields_for_struct {
                let Some((_, sf_field)) = sf.name.split_once('.') else {
                    continue;
                };
                let producer_match = producer_fields_for_struct.iter().find(|pf| {
                    let Some((_, pf_field)) = pf.name.split_once('.') else {
                        return false;
                    };
                    field_names_match(pf_field, sf_field)
                });

                if let Some(pf) = producer_match {
                    let a = CanonicalType::from_lang(&pf.lang, &pf.detail);
                    let b = CanonicalType::from_lang(&sf.lang, &sf.detail);
                    if a != CanonicalType::Unknown && b != CanonicalType::Unknown && a != b {
                        out.push(Mismatch {
                            kind: MismatchKind::TypeMismatch,
                            severity: Severity::Warning,
                            message: format!(
                                "`{struct_name}.{sf_field}` type drift: shared `{}` vs backend `{}`",
                                sf.detail, pf.detail
                            ),
                            producer: Some(pf.node_ref()),
                            consumer: Some(sf.node_ref()),
                        });
                    }
                } else {
                    out.push(Mismatch {
                        kind: MismatchKind::FieldRemoved,
                        severity: Severity::Error,
                        message: format!(
                            "Shared type `{struct_name}` has field `{sf_field}` but backend struct does not",
                        ),
                        producer: None,
                        consumer: Some(sf.node_ref()),
                    });
                }
            }
        }

        // Validate frontend against shared type
        if let Some(consumer_fields_for_iface) = frontend_match {
            for sf in shared_fields_for_struct {
                let Some((_, sf_field)) = sf.name.split_once('.') else {
                    continue;
                };
                let consumer_match = consumer_fields_for_iface.iter().find(|cf| {
                    let Some((_, cf_field)) = cf.name.split_once('.') else {
                        return false;
                    };
                    field_names_match(cf_field, sf_field)
                });

                if let Some(cf) = consumer_match {
                    let a = CanonicalType::from_lang(&sf.lang, &sf.detail);
                    let b = CanonicalType::from_lang(&cf.lang, &cf.detail);
                    if a != CanonicalType::Unknown && b != CanonicalType::Unknown && a != b {
                        out.push(Mismatch {
                            kind: MismatchKind::TypeMismatch,
                            severity: Severity::Warning,
                            message: format!(
                                "`{struct_name}.{sf_field}` type drift: shared `{}` vs frontend `{}`",
                                sf.detail, cf.detail
                            ),
                            producer: Some(sf.node_ref()),
                            consumer: Some(cf.node_ref()),
                        });
                    }
                } else {
                    out.push(Mismatch {
                        kind: MismatchKind::FieldRemoved,
                        severity: Severity::Error,
                        message: format!(
                            "Shared type `{struct_name}` has field `{sf_field}` but frontend interface does not",
                        ),
                        producer: Some(sf.node_ref()),
                        consumer: None,
                    });
                }
            }
        }
    }
}

fn check_columns(nodes: &[ContractNode], out: &mut Vec<Mismatch>) {
    let mut tables: HashSet<String> = HashSet::new();
    let mut present: HashMap<String, HashSet<String>> = HashMap::new();
    let mut dropped: HashMap<(String, String), &ContractNode> = HashMap::new();
    let mut table_node: HashMap<String, &ContractNode> = HashMap::new();
    for n in nodes.iter().filter(|n| n.kind == NodeKind::Column) {
        let Some((t, c)) = n.name.split_once('.') else {
            continue;
        };
        match n.shape.as_str() {
            "present" => {
                tables.insert(t.to_string());
                present
                    .entry(t.to_string())
                    .or_default()
                    .insert(c.to_string());
                table_node.entry(t.to_string()).or_insert(n);
            }
            "dropped" => {
                dropped.insert((t.to_string(), c.to_string()), n);
            }
            _ => {}
        }
    }
    // effective columns = created/added minus dropped, precomputed per table
    let mut effective: HashMap<String, HashSet<String>> = HashMap::new();
    for (t, cols) in &present {
        let mut live = cols.clone();
        for (dt, dc) in dropped.keys() {
            if dt == t {
                live.remove(dc);
            }
        }
        effective.insert(t.clone(), live);
    }
    for r in nodes.iter().filter(|n| n.kind == NodeKind::SqlRef) {
        let Some((t, c)) = r.name.split_once('.') else {
            continue;
        };
        if !tables.contains(t) {
            continue; // unknown table: nothing to check against
        }
        let cols = effective.get(t);
        if !cols.is_some_and(|cols| cols.contains(c)) {
            let producer = dropped
                .get(&(t.to_string(), c.to_string()))
                .copied()
                .or_else(|| table_node.get(t).copied())
                .map(|n| n.node_ref());
            out.push(Mismatch {
                kind: MismatchKind::SchemaColumnDrift,
                severity: Severity::Error,
                message: format!(
                    "SQL references `{}.{c}` but that column is not in the schema",
                    t
                ),
                producer,
                consumer: Some(r.node_ref()),
            });
        }
    }
}

fn check_env(nodes: &[ContractNode], out: &mut Vec<Mismatch>) {
    let keys: HashSet<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::EnvKey)
        .map(|n| n.name.as_str())
        .collect();
    let reads: HashSet<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::EnvRead)
        .map(|n| n.name.as_str())
        .collect();
    for r in nodes.iter().filter(|n| n.kind == NodeKind::EnvRead) {
        if !keys.contains(r.name.as_str()) {
            out.push(Mismatch {
                kind: MismatchKind::MissingEnvKey,
                severity: Severity::Error,
                message: format!("code reads env var `{}` but it is not defined in .env/.env.example/docker-compose", r.name),
                producer: None,
                consumer: Some(r.node_ref()),
            });
        }
    }
    for k in nodes.iter().filter(|n| n.kind == NodeKind::EnvKey) {
        if !reads.contains(k.name.as_str()) {
            out.push(Mismatch {
                kind: MismatchKind::OrphanEnvVar,
                severity: Severity::Warning,
                message: format!("env key `{}` is defined but never read in code", k.name),
                producer: Some(k.node_ref()),
                consumer: None,
            });
        }
    }
}

/// Check response shape drift: compare backend response body fields against
/// frontend/shared type interface fields.
fn check_response_shapes(nodes: &[ContractNode], out: &mut Vec<Mismatch>) {
    let response_shapes: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::ResponseShape)
        .collect();
    let producer_fields: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::JsonField
                && matches!(n.lang.as_str(), "rust" | "python" | "go")
                && n.name.contains('.')
        })
        .collect();
    let consumer_fields: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::JsonField
                && (n.lang == "ts" || n.lang == "js")
                && n.name.contains('.')
                && !is_shared_type_file(&n.file)
        })
        .collect();

    // Group producer fields by struct name (shape)
    let mut producer_fields_by_struct: HashMap<String, Vec<&ContractNode>> = HashMap::new();
    for pf in &producer_fields {
        // pf.name format: "StructName.fieldName", pf.shape = "StructName"
        producer_fields_by_struct
            .entry(pf.shape.clone())
            .or_default()
            .push(pf);
    }

    // Group consumer fields by interface name (shape)
    let mut consumer_fields_by_iface: HashMap<String, Vec<&ContractNode>> = HashMap::new();
    for cf in &consumer_fields {
        // cf.name format: "InterfaceName.fieldName", cf.shape = "InterfaceName"
        consumer_fields_by_iface
            .entry(cf.shape.clone())
            .or_default()
            .push(cf);
    }

    // For each ResponseShape (links route to struct name), compare producer struct fields
    // to consumer interface fields
    for rs in &response_shapes {
        // rs.name format: "ROUTE_NAME.StructName"
        let Some((route_prefix, struct_name)) = rs.name.split_once('.') else {
            continue;
        };

        // Get producer fields for this struct
        let Some(producer_fields_for_struct) = producer_fields_by_struct.get(struct_name) else {
            continue; // no producer struct found (maybe not Serde-serialized)
        };

        // Find matching consumer interface by name heuristic
        let matched_iface = first_matching_key(&consumer_fields_by_iface, |iface| {
            let iface_lower = iface.to_lowercase();
            let struct_lower = struct_name.to_lowercase();
            // Remove common suffixes for matching
            let base = |s: &str| -> String {
                s.strip_suffix("response")
                    .or_else(|| s.strip_suffix("dto"))
                    .or_else(|| s.strip_suffix("input"))
                    .or_else(|| s.strip_suffix("output"))
                    .unwrap_or(s)
                    .to_string()
            };
            let iface_base = base(&iface_lower);
            let struct_base = base(&struct_lower);
            // A bare `Response`/`Dto`/`Input`/`Output` name leaves an empty
            // base, and `""` is a substring of everything: only accept an
            // exact name match in that case instead of matching any interface.
            if iface_base.is_empty() || struct_base.is_empty() {
                return iface_lower == struct_lower;
            }
            iface_base == struct_base
                || iface_lower == struct_lower
                || iface_lower.contains(&struct_base)
                || struct_lower.contains(&iface_base)
        });

        let Some(iface_name) = matched_iface else {
            continue; // no matching consumer interface
        };

        let Some(consumer_fields_for_iface) = consumer_fields_by_iface.get(iface_name) else {
            continue;
        };

        // Compare producer struct fields to consumer interface fields
        for pf in producer_fields_for_struct {
            let Some((_, pf_field)) = pf.name.split_once('.') else {
                continue;
            };
            let consumer_match = consumer_fields_for_iface.iter().find(|cf| {
                let Some((_, cf_field)) = cf.name.split_once('.') else {
                    return false;
                };
                field_names_match(pf_field, cf_field)
            });

            if let Some(cf) = consumer_match {
                // Type check
                let a = CanonicalType::from_lang(&pf.lang, &pf.detail);
                let b = CanonicalType::from_lang(&cf.lang, &cf.detail);
                if a != CanonicalType::Unknown && b != CanonicalType::Unknown && a != b {
                    out.push(Mismatch {
                        kind: MismatchKind::TypeMismatch,
                        severity: Severity::Warning,
                        message: format!(
                            "`{struct_name}.{pf_field}` type drift: backend `{}` vs frontend `{}`",
                            pf.detail, cf.detail
                        ),
                        producer: Some(pf.node_ref()),
                        consumer: Some(cf.node_ref()),
                    });
                }
            } else {
                // Field in producer struct but not in consumer interface
                out.push(Mismatch {
                    kind: MismatchKind::FieldRemoved,
                    severity: Severity::Error,
                    message: format!(
                        "Response struct `{struct_name}` (from `{route_prefix}`) has field `{pf_field}` but consumer interface `{iface_name}` does not",
                    ),
                    producer: Some(pf.node_ref()),
                    consumer: None,
                });
            }
        }

        // Check for extra fields in consumer interface not in producer struct
        for cf in consumer_fields_for_iface {
            let Some((_, cf_field)) = cf.name.split_once('.') else {
                continue;
            };
            let producer_match = producer_fields_for_struct.iter().find(|pf| {
                let Some((_, pf_field)) = pf.name.split_once('.') else {
                    return false;
                };
                field_names_match(pf_field, cf_field)
            });

            if producer_match.is_none() {
                // Field in consumer interface but not in producer struct
                out.push(Mismatch {
                    kind: MismatchKind::FieldRemoved,
                    severity: Severity::Warning,
                    message: format!(
                        "Consumer interface `{iface_name}` has field `{cf_field}` but response struct `{struct_name}` (from `{route_prefix}`) does not",
                    ),
                    producer: None,
                    consumer: Some(cf.node_ref()),
                });
            }
        }
    }
}

// Field types are compared as CanonicalType (see ir.rs); the per-language
// mapping lives in `ir::CanonicalType::from_lang` so extraction and diff share
// one canonicalization.

/// True when an interface name names the given (plural) table: `users` →
/// `User`, `categories` → `Category`, `addresses` → `Address`, `statuses` →
/// `Status`, `boxes` → `Box`. Each candidate is compared in full
/// (case-insensitively), so any number of accepted plural spellings only
/// widens exact matches — it never makes unrelated names collide.
fn table_name_matches_interface(table: &str, iface: &str) -> bool {
    let lower = table.to_lowercase();
    let len = lower.len();
    let mut candidates: Vec<String> = vec![lower.clone()];
    if len > 1 && lower.ends_with('s') {
        candidates.push(lower[..len - 1].to_string());
    }
    if len > 3 && lower.ends_with("ies") {
        candidates.push(format!("{}y", &lower[..len - 3]));
    }
    // `-es` plurals of stems ending in a sibilant (`address`+es, `box`+es,
    // `branch`+es, `dish`+es, `quiz`+es, `status`+es).
    if len > 4
        && ["sses", "shes", "ches", "xes", "zes", "ses"]
            .iter()
            .any(|suffix| lower.ends_with(suffix))
    {
        candidates.push(lower[..len - 2].to_string());
    }
    candidates.iter().any(|c| iface.eq_ignore_ascii_case(c))
}

/// Convert snake_case to camelCase (e.g., "avatar_url" -> "avatarUrl")
fn snake_to_camel(s: &str) -> String {
    let mut result = String::new();
    let mut capitalize_next = false;
    for c in s.chars() {
        if c == '_' {
            capitalize_next = true;
        } else if capitalize_next {
            result.push(c.to_ascii_uppercase());
            capitalize_next = false;
        } else {
            result.push(c);
        }
    }
    result
}

/// Convert camelCase to snake_case (e.g., "avatarUrl" -> "avatar_url").
/// Consecutive uppercase acronym runs are intentionally not collapsed here:
/// `avatarURL` is wire-distinct from `avatar_url`, and only the plain
/// camelCase <-> snake_case mapping is treated as equivalent.
fn camel_to_snake(s: &str) -> String {
    let mut result = String::new();
    for c in s.chars() {
        if c.is_ascii_uppercase() {
            if !result.is_empty() {
                result.push('_');
            }
            result.push(c.to_ascii_lowercase());
        } else {
            result.push(c);
        }
    }
    result
}

/// Check if two field names match across snake_case/camelCase boundary in
/// either direction (`user_id` ↔ `userId`).
fn field_names_match(producer_field: &str, consumer_field: &str) -> bool {
    if producer_field == consumer_field {
        return true;
    }
    snake_to_camel(producer_field) == consumer_field
        || camel_to_snake(consumer_field) == producer_field
        || snake_to_camel(consumer_field) == producer_field
        || camel_to_snake(producer_field) == consumer_field
}

/// Match a producer schema/message name to a consumer schema name. Runtime
/// validator schemas conventionally append `Schema` to the wire type name.
fn schema_name_matches(producer: &str, consumer_schema: &str) -> bool {
    if canonical_name(producer) == canonical_name(consumer_schema) {
        return true;
    }
    consumer_schema
        .strip_suffix("Schema")
        .filter(|base| !base.is_empty())
        .is_some_and(|base| canonical_name(producer) == canonical_name(base))
}

/// Canonicalize a Protobuf field detail. Scalars are already normalized by the
/// extractor; resolve enum references to strings and message references to
/// objects so type drift against TS/runtime schemas is detected.
fn canonical_proto_type(
    detail: &str,
    enums: &HashSet<&str>,
    messages: &HashSet<&str>,
) -> CanonicalType {
    let t = detail.trim();
    let base = t
        .split('|')
        .map(str::trim)
        .find(|p| !p.is_empty() && *p != "null" && *p != "undefined")
        .unwrap_or(t)
        .trim_start_matches('(')
        .trim_end_matches(')')
        .trim();
    if base.ends_with("[]") {
        return CanonicalType::Array;
    }
    if enums.contains(base) {
        return CanonicalType::String;
    }
    if messages.contains(base) {
        return CanonicalType::Object;
    }
    CanonicalType::from_ts(base)
}

// ---------- trace_seam ----------

#[derive(Clone, Debug, Serialize)]
pub struct TraceResult {
    pub query: String,
    pub producers: Vec<ContractNode>,
    pub consumers: Vec<ContractNode>,
}

pub fn trace(nodes: &[ContractNode], query: &str, file: Option<&str>) -> TraceResult {
    let q = query.to_lowercase();
    let matches = nodes.iter().filter(|n| {
        if let Some(f) = file {
            if n.file != f {
                return false;
            }
        }
        let hay = format!("{} {} {}", n.name, n.shape, n.detail).to_lowercase();
        hay.contains(&q)
    });
    let mut producers = Vec::new();
    let mut consumers = Vec::new();
    for n in matches {
        if n.kind.is_producer()
            || (n.kind == NodeKind::JsonField
                && matches!(n.lang.as_str(), "rust" | "python" | "go" | "proto"))
        {
            producers.push(n.clone());
        } else {
            consumers.push(n.clone());
        }
    }
    let sort_nodes = |v: &mut Vec<ContractNode>| {
        v.sort_by(|a, b| {
            (a.file.as_str(), a.line, a.name.as_str(), a.id.as_str()).cmp(&(
                b.file.as_str(),
                b.line,
                b.name.as_str(),
                b.id.as_str(),
            ))
        });
    };
    sort_nodes(&mut producers);
    sort_nodes(&mut consumers);
    TraceResult {
        query: query.to_string(),
        producers,
        consumers,
    }
}

// ---------- find_dead_contracts ----------

#[derive(Clone, Debug, Serialize)]
pub struct DeadContract {
    pub kind: String,
    pub node: ContractNode,
    pub note: String,
}

pub fn dead_contracts(nodes: &[ContractNode]) -> Vec<DeadContract> {
    let mut out = Vec::new();
    let routes: Vec<&ContractNode> = nodes.iter().filter(|n| n.kind == NodeKind::Route).collect();
    let fetches: Vec<&ContractNode> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::FetchCall)
        .collect();

    for r in &routes {
        let Some((rm, rp)) = r.name.split_once(' ') else {
            continue;
        };
        let rsegs = normalize_route_path(rp);
        let used = fetches.iter().any(|f| {
            let Some((fm, fp)) = f.name.split_once(' ') else {
                return false;
            };
            fm.eq_ignore_ascii_case(rm) && route_path_matches(&rsegs, &normalize_route_path(fp))
        });
        if !used {
            out.push(DeadContract {
                kind: "unused_route".to_string(),
                node: (*r).clone(),
                note: "backend route has zero frontend callers".to_string(),
            });
        }
    }
    for f in &fetches {
        let Some((fm, fp)) = f.name.split_once(' ') else {
            continue;
        };
        let fsegs = normalize_route_path(fp);
        let exists = routes.iter().any(|r| {
            let Some((rm, rp)) = r.name.split_once(' ') else {
                return false;
            };
            rm.eq_ignore_ascii_case(fm) && route_path_matches(&normalize_route_path(rp), &fsegs)
        });
        if !exists {
            out.push(DeadContract {
                kind: "fetch_without_route".to_string(),
                node: (*f).clone(),
                note: "frontend call targets a non-existent route".to_string(),
            });
        }
    }
    let reads: HashSet<&str> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::EnvRead)
        .map(|n| n.name.as_str())
        .collect();
    for k in nodes.iter().filter(|n| n.kind == NodeKind::EnvKey) {
        if !reads.contains(k.name.as_str()) {
            out.push(DeadContract {
                kind: "unused_env_key".to_string(),
                node: k.clone(),
                note: "defined env key is never read in code".to_string(),
            });
        }
    }
    out.sort_by(|a, b| {
        (
            a.kind.as_str(),
            a.node.file.as_str(),
            a.node.line,
            a.node.name.as_str(),
            a.node.id.as_str(),
        )
            .cmp(&(
                b.kind.as_str(),
                b.node.file.as_str(),
                b.node.line,
                b.node.name.as_str(),
                b.node.id.as_str(),
            ))
    });
    out
}

// ---------- seam_map ----------

#[derive(Clone, Debug, Serialize)]
pub struct BoundarySummary {
    pub boundary: &'static str,
    pub producers: usize,
    pub consumers: usize,
    pub examples: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SeamMap {
    pub boundaries: Vec<BoundarySummary>,
    pub totals: BTreeMap<String, usize>,
}

pub fn seam_map(nodes: &[ContractNode]) -> SeamMap {
    let count = |k: NodeKind| nodes.iter().filter(|n| n.kind == k).count();
    let examples = |k: NodeKind| {
        let mut matches: Vec<&ContractNode> = nodes.iter().filter(|n| n.kind == k).collect();
        matches.sort_by(|a, b| {
            (a.file.as_str(), a.line, a.name.as_str(), a.id.as_str()).cmp(&(
                b.file.as_str(),
                b.line,
                b.name.as_str(),
                b.id.as_str(),
            ))
        });
        matches
            .into_iter()
            .take(5)
            .map(|n| format!("{} ({}:{})", n.name, n.file, n.line))
            .collect()
    };
    let boundaries = vec![
        BoundarySummary {
            boundary: "api_frontend",
            producers: count(NodeKind::Route),
            consumers: count(NodeKind::FetchCall),
            examples: examples(NodeKind::Route),
        },
        BoundarySummary {
            boundary: "schema_sql",
            producers: count(NodeKind::Column),
            consumers: count(NodeKind::SqlRef),
            examples: examples(NodeKind::Column),
        },
        BoundarySummary {
            boundary: "env_config",
            producers: count(NodeKind::EnvKey),
            consumers: count(NodeKind::EnvRead),
            examples: examples(NodeKind::EnvKey),
        },
        BoundarySummary {
            boundary: "response_shape",
            producers: count(NodeKind::ResponseShape),
            consumers: count(NodeKind::JsonField), // consumers compare against interface fields
            examples: examples(NodeKind::ResponseShape),
        },
    ];
    let mut totals = BTreeMap::new();
    for k in [
        NodeKind::Route,
        NodeKind::FetchCall,
        NodeKind::JsonField,
        NodeKind::Column,
        NodeKind::SqlRef,
        NodeKind::EnvKey,
        NodeKind::EnvRead,
        NodeKind::ResponseShape,
    ] {
        totals.insert(k.as_str().to_string(), count(k));
    }
    SeamMap { boundaries, totals }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(
        kind: NodeKind,
        lang: &str,
        file: &str,
        line: u32,
        name: &str,
        shape: &str,
        detail: &str,
    ) -> ContractNode {
        ContractNode::new(
            kind,
            lang,
            file,
            line,
            name.to_string(),
            shape.to_string(),
            detail.to_string(),
        )
    }

    fn response_shape(route: &str, struct_name: &str) -> ContractNode {
        node(
            NodeKind::ResponseShape,
            "rust",
            "src/api.rs",
            10,
            &format!("{route}.{struct_name}"),
            "struct",
            "Json<Order>",
        )
    }

    fn rust_field(struct_name: &str, field: &str, ty: &str) -> ContractNode {
        node(
            NodeKind::JsonField,
            "rust",
            "src/api.rs",
            5,
            &format!("{struct_name}.{field}"),
            struct_name,
            ty,
        )
    }

    fn ts_field(iface: &str, field: &str, ty: &str) -> ContractNode {
        node(
            NodeKind::JsonField,
            "ts",
            "web/types.ts",
            3,
            &format!("{iface}.{field}"),
            iface,
            ty,
        )
    }

    /// A response struct whose name is only a suffix (`Response`, `DTO`, ...)
    /// leaves an empty base after suffix stripping. It must not match an
    /// arbitrary consumer interface (`""` is a substring of everything).
    #[test]
    fn response_shape_with_empty_base_does_not_match_unrelated_interface() {
        let nodes = vec![
            response_shape("GET /api/orders", "Response"),
            rust_field("Response", "id", "u64"),
            ts_field("TotallyUnrelated", "somethingElse", "string"),
        ];
        let mismatches = verify(&nodes);
        let shape_mismatches: Vec<_> = mismatches
            .iter()
            .filter(|m| {
                m.message.contains("consumer interface") || m.message.contains("response struct")
            })
            .collect();
        assert!(
            shape_mismatches.is_empty(),
            "empty interface base must not match unrelated interfaces: {shape_mismatches:?}"
        );
    }

    /// When several consumer interfaces satisfy the heuristic, the winner must
    /// be chosen deterministically (lexicographically first) instead of in
    /// `HashMap` iteration order, which varies between processes.
    #[test]
    fn ambiguous_interface_match_is_deterministic() {
        let nodes = vec![
            response_shape("GET /api/orders", "Order"),
            rust_field("Order", "extra", "string"),
            ts_field("OrderList", "id", "number"),
            ts_field("OrderPage", "id", "number"),
        ];
        let mismatches = verify(&nodes);
        let shape_mismatches: Vec<_> = mismatches
            .iter()
            .filter(|m| {
                m.message.contains("consumer interface") || m.message.contains("response struct")
            })
            .collect();
        assert_eq!(
            shape_mismatches.len(),
            2,
            "expected producer+consumer response-shape mismatches: {shape_mismatches:?}"
        );
        assert!(
            shape_mismatches
                .iter()
                .all(|m| m.message.contains("OrderList")),
            "deterministic pick should be the lexicographically first interface: {shape_mismatches:?}"
        );
        // Stable across repeated verification of the same input.
        assert_eq!(format!("{mismatches:?}"), format!("{:?}", verify(&nodes)));
    }

    /// Plural table names that are not a plain `+s` (`categories`, `addresses`,
    /// `boxes`) must still match their singular TS interface; otherwise every
    /// field of such a model is reported as removed.
    #[test]
    fn prisma_plural_tables_match_singular_interfaces() {
        for (table, iface) in [
            ("categories", "Category"),
            ("addresses", "Address"),
            ("boxes", "Box"),
            ("statuses", "Status"),
            ("users", "User"),
        ] {
            let nodes = vec![
                node(
                    NodeKind::Column,
                    "prisma",
                    "prisma/schema.prisma",
                    4,
                    &format!("{table}.slug"),
                    "present",
                    "String",
                ),
                ts_field(iface, "slug", "string"),
            ];
            let mismatches = verify(&nodes);
            assert!(
                mismatches.is_empty(),
                "prisma table `{table}` should match interface `{iface}`: {mismatches:?}"
            );
        }
    }

    /// Singularization must not invent matches for non-plural names that merely
    /// end in `s` (`status`, `class`), and a genuinely missing column must still
    /// be reported.
    #[test]
    fn prisma_missing_column_still_reported_for_sibilant_tables() {
        let nodes = vec![
            node(
                NodeKind::Column,
                "prisma",
                "prisma/schema.prisma",
                4,
                "statuses.slug",
                "present",
                "String",
            ),
            ts_field("Status", "missing", "string"),
        ];
        let mismatches = verify(&nodes);
        assert_eq!(mismatches.len(), 1, "expected one mismatch: {mismatches:?}");
        assert_eq!(mismatches[0].kind, MismatchKind::FieldRemoved);
    }
}
