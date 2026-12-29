//! Retrieval algorithms over authorized snapshots. Core owns the snapshots,
//! provider lifecycle, dispatch leases and post-retrieval version checks.

use neuromita_contracts::retrieval_contract;
use neuromita_memory::memory;

pub mod document_generation;
pub mod document_index;
pub mod embedding;
pub mod forgotten_recall;
pub mod graph;
pub mod memory_context;
pub mod memory_names;
pub mod reranking;
pub mod retrieval_fusion;
pub mod scoped_fts;
