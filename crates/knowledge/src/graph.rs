//! Queryable, source-versioned graph projection over canonical Timeline memories.
//! Extraction is a proposed MemoryCommand, never a second mutable graph store.

use std::{collections::BTreeSet, future::Future, pin::Pin};

use crate::memory::{
    CharacterMemories, MAX_SOURCE_RELATIONS, MemoryCommand, MemoryKind, MemoryRecord,
    MemoryRelation, MemoryState, ProvenancedRelation,
};

use super::memory_context::tokens;

pub type GraphExtractionFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<MemoryRelation>, GraphError>> + Send + 'a>>;

pub trait GraphExtractor: Send + Sync {
    fn extract<'a>(&'a self, source: &'a MemoryRecord) -> GraphExtractionFuture<'a>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphError {
    InvalidSource,
    InvalidRelations,
    InvalidQuery,
    Provider(String),
}

/// Captured together with the character-specific Timeline memory snapshot.
/// Callers must apply the proposed command against that original snapshot,
/// and the character domain validates the source revision a second time.
#[derive(Debug, Clone)]
pub struct GraphExtractionSource {
    pub record: MemoryRecord,
    pub revision: u64,
}

impl GraphExtractionSource {
    pub fn new(record: MemoryRecord, revision: u64) -> Result<Self, GraphError> {
        if revision == 0
            || record.state != MemoryState::Active
            || !matches!(record.kind, MemoryKind::Fact | MemoryKind::RagOnly)
            || !record.is_valid()
        {
            return Err(GraphError::InvalidSource);
        }
        Ok(Self { record, revision })
    }
}

/// A typed, bounded extractor result; does not write until CharacterHandler
/// resolves and atomically appends it through the ordinary memory boundary.
pub async fn propose_extraction(
    extractor: &dyn GraphExtractor,
    source: &GraphExtractionSource,
) -> Result<MemoryCommand, GraphError> {
    propose_relations(source, extractor.extract(&source.record).await?)
}

/// Decode Python structured-response triples from the same generation turn.
/// The caller supplies the captured memory source; no unrelated event or
/// unsourced graph relation is invented when the response lacks one.
pub fn propose_inline_relations(
    source: &GraphExtractionSource,
    triples: &[String],
) -> Result<MemoryCommand, GraphError> {
    if triples.len() > MAX_SOURCE_RELATIONS {
        return Err(GraphError::InvalidRelations);
    }
    let mut relations = Vec::with_capacity(triples.len());
    for triple in triples {
        relations.push(MemoryRelation::parse_triple(triple).ok_or(GraphError::InvalidRelations)?);
    }
    propose_relations(source, relations)
}

fn propose_relations(
    source: &GraphExtractionSource,
    relations: Vec<MemoryRelation>,
) -> Result<MemoryCommand, GraphError> {
    if source.revision == 0
        || source.record.state != MemoryState::Active
        || !matches!(source.record.kind, MemoryKind::Fact | MemoryKind::RagOnly)
        || !source.record.is_valid()
        || relations.len() > MAX_SOURCE_RELATIONS
        || relations.iter().any(|relation| !relation.is_valid())
        || relations.iter().collect::<BTreeSet<_>>().len() != relations.len()
    {
        return Err(GraphError::InvalidRelations);
    }
    Ok(MemoryCommand::ReplaceExtractedRelations {
        source: source.record.id,
        expected_revision: source.revision,
        relations,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphHit {
    pub provenance: ProvenancedRelation,
    pub matching_terms: usize,
}

/// Deterministic lexical graph baseline. The caller supplies one captured
/// character projection; expired, deleted and reprocessed sources are excluded.
pub fn query_extracted_graph(
    snapshot: &CharacterMemories,
    query: &str,
    as_of_unix_ms: u64,
    limit: usize,
) -> Result<Vec<GraphHit>, GraphError> {
    let terms = tokens(query);
    let names = super::memory_names::MemoryNames::from_query(query);
    if terms.is_empty() || !(1..=64).contains(&limit) {
        return Err(GraphError::InvalidQuery);
    }
    let mut hits = snapshot
        .extracted_relations_at(as_of_unix_ms)
        .into_iter()
        .filter_map(|relation| {
            let combined = format!(
                "{} {} {}",
                relation.relation.subject, relation.relation.predicate, relation.relation.object
            );
            let matching_terms = terms
                .intersection(&tokens(&names.document(&combined, &[])))
                .count();
            (matching_terms > 0).then_some(GraphHit {
                provenance: relation,
                matching_terms,
            })
        })
        .collect::<Vec<_>>();
    hits.sort_by(|a, b| {
        b.matching_terms
            .cmp(&a.matching_terms)
            .then_with(|| a.provenance.source.cmp(&b.provenance.source))
            .then_with(|| a.provenance.relation.cmp(&b.provenance.relation))
    });
    hits.truncate(limit);
    Ok(hits)
}
