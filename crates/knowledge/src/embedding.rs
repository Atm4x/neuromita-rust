use std::{future::Future, pin::Pin, sync::Arc};

pub use crate::retrieval_contract::EmbeddingSpace;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbeddingPurpose {
    Query,
    Document,
}

pub use crate::retrieval_contract::EmbeddingError;

#[derive(Debug, Clone)]
pub struct Embedding {
    values: Arc<[f32]>,
    space: EmbeddingSpace,
}

impl Embedding {
    pub fn new(values: Vec<f32>, space: &EmbeddingSpace) -> Result<Self, EmbeddingError> {
        if values.len() != space.dimensions || !values.iter().all(|value| value.is_finite()) {
            return Err(EmbeddingError::Response(
                "nonfinite or dimension-mismatched vector".into(),
            ));
        }
        let norm = values
            .iter()
            .map(|v| f64::from(*v) * f64::from(*v))
            .sum::<f64>()
            .sqrt();
        if !norm.is_finite() || norm <= 0.0 {
            return Err(EmbeddingError::Response(
                "zero or invalid vector norm".into(),
            ));
        }
        Ok(Self {
            space: space.clone(),
            values: values
                .into_iter()
                .map(|value| (f64::from(value) / norm) as f32)
                .collect(),
        })
    }

    pub fn ensure_space(&self, expected: &EmbeddingSpace) -> Result<(), EmbeddingError> {
        if self.space != *expected {
            return Err(EmbeddingError::ModelSpaceMismatch {
                expected: Box::new(expected.clone()),
                actual: Box::new(self.space.clone()),
            });
        }
        Ok(())
    }

    /// Check a provider response without exposing the underlying vector.
    pub fn has_valid_values(&self, dimensions: usize) -> bool {
        self.values.len() == dimensions && self.values.iter().all(|value| value.is_finite())
    }

    pub fn similarity(&self, other: &Self) -> f64 {
        debug_assert_eq!(self.space, other.space);
        self.values
            .iter()
            .zip(other.values.iter())
            .map(|(a, b)| f64::from(*a) * f64::from(*b))
            .sum()
    }
}

pub type EmbeddingFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, EmbeddingError>> + Send + 'a>>;

pub trait EmbeddingProvider: Send + Sync {
    fn space(&self) -> &EmbeddingSpace;
    fn embed(&self, purpose: EmbeddingPurpose, text: String) -> EmbeddingFuture<'_, Embedding>;
    /// Number of actual HTTP or in-process calls used for a successful document batch.
    fn document_request_count(&self, document_count: usize) -> usize {
        document_count
    }
    fn embed_documents(&self, texts: Vec<String>) -> EmbeddingFuture<'_, Vec<Embedding>> {
        Box::pin(async move {
            let mut embeddings = Vec::with_capacity(texts.len());
            for text in texts {
                embeddings.push(self.embed(EmbeddingPurpose::Document, text).await?);
            }
            Ok(embeddings)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_nonfinite_zero_and_dimension_mismatch() {
        let space = EmbeddingSpace::new("backend", "model", "protocol", 2).unwrap();
        assert!(Embedding::new(vec![0.0, 0.0], &space).is_err());
        assert!(Embedding::new(vec![1.0], &space).is_err());
        assert!(Embedding::new(vec![1.0, f32::NAN], &space).is_err());
        let x = Embedding::new(vec![3.0, 4.0], &space).unwrap();
        assert!((x.similarity(&x) - 1.0).abs() < 1e-6);
    }
}
