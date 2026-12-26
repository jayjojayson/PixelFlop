//! Fertigung und Berechnung, die mit dem Modell gesichert werden.

use crate::refs::BodyId;
use crate::{cam, fem};
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Works {
    pub mill: cam::Job,
    pub mill_on: Option<BodyId>,
    pub study: fem::Study,
    pub study_on: Option<BodyId>,
}
