pub mod store;

use std::collections::{HashMap, HashSet, VecDeque};

use ark_types::ArkError;
use serde::{Deserialize, Serialize};
pub use store::{GraphNode, GraphSubgraph, PathStep, PersistentKnowledgeGraph};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Document,
    Concept,
    Entity,
    Place,
    PersonalNote,
}

impl NodeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Concept => "concept",
            Self::Entity => "entity",
            Self::Place => "place",
            Self::PersonalNote => "personal_note",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "concept" => Self::Concept,
            "entity" => Self::Entity,
            "place" => Self::Place,
            "personal_note" => Self::PersonalNote,
            _ => Self::Document,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelationKind {
    References,
    PartOf,
    RelatedTo,
    SameAs,
    Explains,
    Contradicts,
    LocatedIn,
}

impl RelationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::References => "references",
            Self::PartOf => "part_of",
            Self::RelatedTo => "related_to",
            Self::SameAs => "same_as",
            Self::Explains => "explains",
            Self::Contradicts => "contradicts",
            Self::LocatedIn => "located_in",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "part_of" => Self::PartOf,
            "related_to" => Self::RelatedTo,
            "same_as" => Self::SameAs,
            "explains" => Self::Explains,
            "contradicts" => Self::Contradicts,
            "located_in" => Self::LocatedIn,
            _ => Self::References,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeOrigin {
    SourceExplicit,
    ExtractedLink,
    MetadataMatched,
    AutoInferred,
    UserCreated,
}

impl EdgeOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SourceExplicit => "source_explicit",
            Self::ExtractedLink => "extracted_link",
            Self::MetadataMatched => "metadata_matched",
            Self::AutoInferred => "auto_inferred",
            Self::UserCreated => "user_created",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "extracted_link" => Self::ExtractedLink,
            "metadata_matched" => Self::MetadataMatched,
            "auto_inferred" => Self::AutoInferred,
            "user_created" => Self::UserCreated,
            _ => Self::SourceExplicit,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeStatus {
    Candidate,
    Accepted,
    Rejected,
}

impl EdgeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Candidate => "candidate",
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "candidate" => Self::Candidate,
            "rejected" => Self::Rejected,
            _ => Self::Accepted,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphEdge {
    pub edge_id: Option<i64>,
    pub from_id: String,
    pub to_id: String,
    pub relation: RelationKind,
    pub origin: EdgeOrigin,
    pub status: EdgeStatus,
    pub confidence: Option<f32>,
    pub explanation: String,
}

impl GraphEdge {
    /// Creates a verified edge while enforcing ARK's provenance invariant:
    /// inferred relationships must never be marked `Accepted` without explicit review
    /// and must carry an explanation of how they were discovered.
    pub fn new(
        from_id: impl Into<String>,
        to_id: impl Into<String>,
        relation: RelationKind,
        origin: EdgeOrigin,
        status: EdgeStatus,
        confidence: Option<f32>,
        explanation: impl Into<String>,
    ) -> Result<Self, ArkError> {
        let explanation_str = explanation.into();
        if explanation_str.trim().is_empty() {
            return Err(ArkError::GraphInvariant(
                "every graph edge must provide a provenance explanation",
            ));
        }
        if origin == EdgeOrigin::AutoInferred && status == EdgeStatus::Accepted {
            return Err(ArkError::GraphInvariant(
                "automatically inferred edges must start as 'candidate', not 'accepted'",
            ));
        }
        if let Some(c) = confidence
            && !(0.0..=1.0).contains(&c)
        {
            return Err(ArkError::GraphInvariant(
                "confidence value must be within [0.0, 1.0]",
            ));
        }

        Ok(Self {
            edge_id: None,
            from_id: from_id.into(),
            to_id: to_id.into(),
            relation,
            origin,
            status,
            confidence,
            explanation: explanation_str,
        })
    }
}

/// Bounded in-memory adjacency graph enforcing depth and node budgets for weak hardware.
#[derive(Debug, Default, Clone)]
pub struct KnowledgeGraph {
    outgoing: HashMap<String, Vec<GraphEdge>>,
}

impl KnowledgeGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_edge(&mut self, edge: GraphEdge) {
        self.outgoing
            .entry(edge.from_id.clone())
            .or_default()
            .push(edge);
    }

    pub fn traverse_bounded(
        &self,
        start_id: &str,
        max_depth: usize,
        max_nodes: usize,
        include_candidates: bool,
    ) -> Vec<GraphEdge> {
        if max_depth == 0 || max_nodes == 0 {
            return Vec::new();
        }

        let mut visited: HashSet<String> = HashSet::new();
        let mut queue: VecDeque<(String, usize)> = VecDeque::new();
        let mut collected = Vec::new();

        visited.insert(start_id.to_owned());
        queue.push_back((start_id.to_owned(), 0));

        while let Some((node, depth)) = queue.pop_front() {
            if depth >= max_depth {
                continue;
            }
            if let Some(edges) = self.outgoing.get(&node) {
                for edge in edges {
                    if edge.status == EdgeStatus::Rejected {
                        continue;
                    }
                    if !include_candidates && edge.status == EdgeStatus::Candidate {
                        continue;
                    }
                    if visited.len() >= max_nodes && !visited.contains(&edge.to_id) {
                        continue;
                    }
                    collected.push(edge.clone());
                    if visited.insert(edge.to_id.clone()) {
                        queue.push_back((edge.to_id.clone(), depth + 1));
                    }
                }
            }
        }
        collected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_inferred_edge_candidate_policy() {
        let invalid = GraphEdge::new(
            "ark:concept:gravity",
            "ark:concept:tides",
            RelationKind::RelatedTo,
            EdgeOrigin::AutoInferred,
            EdgeStatus::Accepted,
            Some(0.85),
            "co-occurrence",
        );
        assert!(invalid.is_err());

        let valid = GraphEdge::new(
            "ark:concept:gravity",
            "ark:concept:tides",
            RelationKind::RelatedTo,
            EdgeOrigin::AutoInferred,
            EdgeStatus::Candidate,
            Some(0.85),
            "co-occurrence v1",
        );
        assert!(valid.is_ok());
    }

    #[test]
    fn respects_candidate_filter_and_depth_budget() {
        let mut graph = KnowledgeGraph::new();
        graph.add_edge(
            GraphEdge::new(
                "A",
                "B",
                RelationKind::References,
                EdgeOrigin::SourceExplicit,
                EdgeStatus::Accepted,
                None,
                "explicit wiki link",
            )
            .expect("valid edge"),
        );
        graph.add_edge(
            GraphEdge::new(
                "B",
                "C",
                RelationKind::RelatedTo,
                EdgeOrigin::AutoInferred,
                EdgeStatus::Candidate,
                Some(0.72),
                "shared terms",
            )
            .expect("valid edge"),
        );

        let explicit_only = graph.traverse_bounded("A", 3, 50, false);
        assert_eq!(explicit_only.len(), 1);

        let with_candidates = graph.traverse_bounded("A", 3, 50, true);
        assert_eq!(with_candidates.len(), 2);

        let depth_one = graph.traverse_bounded("A", 1, 50, true);
        assert_eq!(depth_one.len(), 1);
    }
}
