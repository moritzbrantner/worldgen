//! The settlement rules as JSON (#292): overrides of a rule set, merged over
//! it and checked, so a file or a procgen-studio graph can change what the
//! levels make. The rules' own fields are the schema
//! (`docs/studio-producer.md`).

use std::{fmt, ops::RangeInclusive};

use serde_json::Value;

use super::*;

/// The most entries a list of rules may have: the draws of a plot's
/// placements are numbered so far apart.
const MOST_ENTRIES: usize = 64;

/// What is wrong with a rule set, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RulesError {
    /// The field, such as `kinds[0].green.radius`; empty for the whole.
    pub field: String,
    pub problem: String,
}

impl RulesError {
    fn new(field: impl Into<String>, problem: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            problem: problem.into(),
        }
    }

    /// The error with its field named from the document `parent` is in.
    pub fn inside(mut self, parent: &str) -> Self {
        self.field = match self.field.as_str() {
            "" => parent.into(),
            field => format!("{parent}.{field}"),
        };
        self
    }
}

impl fmt::Display for RulesError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.field.is_empty() {
            write!(formatter, "{}: ", self.field)?;
        }
        formatter.write_str(&self.problem)
    }
}

impl std::error::Error for RulesError {}

/// A lower and an upper limit as JSON, which has no infinity: `null` is none.
pub(super) mod limits {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(limits: &[f32; 2], serializer: S) -> Result<S::Ok, S::Error> {
        limits
            .map(|limit| limit.is_finite().then_some(limit))
            .serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[f32; 2], D::Error> {
        let limits = <[Option<f32>; 2]>::deserialize(deserializer)?;
        Ok(limits.map(|limit| limit.unwrap_or(f32::INFINITY)))
    }
}

/// `over` laid over `value`: objects field by field, anything else, lists
/// too, whole.
fn merge(value: &mut Value, over: &Value) {
    match (value, over) {
        (Value::Object(fields), Value::Object(over)) => {
            for (name, over) in over {
                merge(fields.entry(name).or_insert(Value::Null), over);
            }
        }
        (value, over) => *value = over.clone(),
    }
}

impl SettlementRules {
    /// These rules with the fields `overrides` gives in place of their own:
    /// an object is merged field by field, a list replaces the whole list.
    pub fn overridden(&self, overrides: &Value) -> Result<Self, RulesError> {
        let mut merged = serde_json::to_value(self)
            .map_err(|error| RulesError::new(String::new(), error.to_string()))?;
        merge(&mut merged, overrides);
        let rules: Self = serde_path_to_error::deserialize(merged).map_err(|error| {
            let field = match error.path().to_string() {
                root if root == "." => String::new(),
                field => field,
            };
            RulesError::new(field, error.inner().to_string())
        })?;
        rules.check()?;
        Ok(rules)
    }

    /// Checks that every value is one the levels can read: a layout that
    /// ends, of a size worth waiting for, whose parts lie within the
    /// margins its chunks look for them in ([`super::super::PLAN_MARGIN`]).
    pub fn check(&self) -> Checked {
        let inside = |part: &'static str| move |error: RulesError| error.inside(part);
        self.region.check().map_err(inside("region"))?;
        self.suitability.check().map_err(inside("suitability"))?;
        // Each cell a road can reach over is searched for both its ends.
        within("roads.maxLink", self.roads.max_link, 0.0..=3000.0)?;
        if self.roads.max_link > self.region.cell * 4.0 {
            return Err(RulesError::new(
                "roads.maxLink",
                "must be at most 4 times region.cell",
            ));
        }
        self.roads.path.check().map_err(inside("roads.path"))?;
        each("kinds", &self.kinds, KindRules::check)?;
        for (index, rules) in self.kinds.iter().enumerate() {
            if self.kinds[..index].iter().any(|k| k.kind == rules.kind) {
                return Err(RulesError::new(
                    format!("kinds[{index}].kind"),
                    "is given twice",
                ));
            }
        }
        each("ways", &self.ways, |rule| {
            share("share", rule.share)?;
            rule.style.check().map_err(inside("style"))
        })?;
        self.farm.check().map_err(inside("farm"))?;
        self.plots.check().map_err(inside("plots"))?;
        each("placements", &self.placements, PlacementRule::check)
    }
}

type Checked = Result<(), RulesError>;

fn within(field: &str, value: f32, range: RangeInclusive<f32>) -> Checked {
    if range.contains(&value) {
        return Ok(());
    }
    let (least, most) = range.into_inner();
    let problem = if most < f32::MAX {
        format!("must be {least} to {most}")
    } else {
        format!("must be {least} or more")
    };
    Err(RulesError::new(field, problem))
}

fn count(field: &str, value: u32, range: RangeInclusive<u32>) -> Checked {
    if range.contains(&value) {
        return Ok(());
    }
    let (least, most) = range.into_inner();
    Err(RulesError::new(field, format!("must be {least} to {most}")))
}

fn share(field: &str, value: f32) -> Checked {
    within(field, value, 0.0..=1.0)
}

/// A share by the green and one at the outline, in either order.
fn shares(field: &str, values: [f32; 2]) -> Checked {
    values.into_iter().try_for_each(|value| share(field, value))
}

/// A least and a most value.
fn span(field: &str, [low, high]: [f32; 2], range: RangeInclusive<f32>) -> Checked {
    within(field, low, range.clone())?;
    within(field, high, range)?;
    if low > high {
        return Err(RulesError::new(field, "must give the lesser value first"));
    }
    Ok(())
}

/// Where something starts to change and where it is done.
fn ramp(field: &str, values: [f32; 2], range: RangeInclusive<f32>) -> Checked {
    span(field, values, range)?;
    if values[0] == values[1] {
        return Err(RulesError::new(field, "must give two different values"));
    }
    Ok(())
}

fn each<T>(field: &str, list: &[T], check: impl Fn(&T) -> Checked) -> Checked {
    if list.len() > MOST_ENTRIES {
        return Err(RulesError::new(
            field,
            format!("must have at most {MOST_ENTRIES} entries"),
        ));
    }
    list.iter().enumerate().try_for_each(|(index, entry)| {
        check(entry).map_err(|error| error.inside(&format!("{field}[{index}]")))
    })
}

impl RegionRules {
    fn check(&self) -> Checked {
        within("cell", self.cell, 240.0..=10_000.0)?;
        count("candidates", self.candidates, 1..=16)?;
        within("density", self.density, 0.0..=f32::MAX)?;
        share("share", self.share)
    }
}

impl SuitabilityRules {
    fn check(&self) -> Checked {
        for biome in self.biome {
            share("biome", biome)?;
        }
        ramp("flat", self.flat, 0.0..=10.0)?;
        within("probe", self.probe, 0.5..=100.0)?;
        ramp("low", self.low, -1000.0..=1000.0)?;
        ramp("waterReach", self.water_reach, 0.0..=1000.0)?;
        within("waterBonus", self.water_bonus, 0.0..=10.0)?;
        ramp("waterKeep", self.water_keep, 0.0..=1000.0)
    }
}

impl PathRules {
    /// The costs stay small enough for a whole route's sum in millimetres.
    fn check(&self) -> Checked {
        within("step", self.step, 2.0..=50.0)?;
        let [length_share, least, most] = self.corridor;
        share("corridor", length_share)?;
        span("corridor", [least, most], 0.0..=400.0)?;
        within("maxGrade", self.max_grade, 0.005..=10.0)?;
        within("gradeCost", self.grade_cost, 0.0..=1000.0)?;
        within("relief", self.relief, 0.0..=50.0)?;
        within("curvature", self.curvature, 0.0..=10_000.0)?;
        within("waterCost", self.water_cost, 0.0..=100_000.0)?;
        within("fordDepth", self.ford_depth, 0.0..=100.0)?;
        within("deepCost", self.deep_cost, 0.0..=100_000.0)?;
        within("simplify", self.simplify, 0.0..=50.0)?;
        // Each pass doubles the route's points.
        count("smoothing", self.smoothing, 0..=6)
    }
}

impl KindRules {
    fn check(&self) -> Checked {
        if self.kind == SettlementKind::Farm {
            return Err(RulesError::new("kind", "a farm's rules are farm, not here"));
        }
        share("minScore", self.min_score)?;
        within("radius", self.radius, 20.0..=400.0)?;
        within("green.radius", self.green.radius, 0.0..=200.0)?;
        if self.green.radius > self.radius * 0.5 {
            return Err(RulesError::new(
                "green.radius",
                "must be at most half the settlement's radius",
            ));
        }
        // Together below 1, so the outline never reaches its centre.
        span("green.stretch", self.green.stretch, 0.0..=0.6)?;
        within("green.slope", self.green.slope, 0.001..=10.0)?;
        within("green.wobble", self.green.wobble, 0.0..=0.15)?;
        count("streets", self.streets, 0..=12)?;
        self.path.check().map_err(|error| error.inside("path"))?;
        within("lanes.room", self.lanes.room, 1.0..=1000.0)?;
        share("lanes.share", self.lanes.share)?;
        count("lanes.most", self.lanes.most, 0..=7)?;
        within("lanes.wander", self.lanes.wander, 0.0..=50.0)?;
        each("plots", &self.plots, |size| {
            shares("share", size.share)?;
            span("width", size.width, 2.0..=200.0)?;
            span("depth", size.depth, 2.0..=200.0)
        })?;
        within("minDepth", self.min_depth, 2.0..=200.0)?;
        shares("houseShare", self.house_share)?;
        each("vacant", &self.vacant, |vacant| {
            shares("share", vacant.share)
        })?;
        within("plotRise", self.plot_rise, 0.0..=100.0)
    }
}

impl WayStyle {
    fn check(&self) -> Checked {
        within("width", self.width, 0.3..=20.0)?;
        each("surfaces", &self.surfaces, |(reach, _)| {
            within("", *reach, 0.0..=100.0)
        })?;
        if let Profile::Ruts { width, apart } = self.profile {
            within("profile.ruts.width", width, 0.05..=20.0)?;
            within("profile.ruts.apart", apart, 0.0..=20.0)?;
        }
        within("edge", self.edge, 0.0..=5.0)
    }
}

impl FarmRules {
    /// Its plot lies within `search` twice and 20 m of its spot, where a plan
    /// looks for it ([`super::super::SettlementPlan::of_area`]).
    fn check(&self) -> Checked {
        within("cell", self.cell, 40.0..=10_000.0)?;
        share("share", self.share)?;
        share("minSuitability", self.min_suitability)?;
        within("keep", self.keep, 0.0..=500.0)?;
        within("search", self.search, 0.0..=50.0)?;
        within("garden", self.garden, 0.0..=8.0)?;
        within("gate", self.gate, 0.0..=20.0)
    }
}

impl PlotRules {
    fn check(&self) -> Checked {
        each("divisions", &self.divisions, |division| {
            let [low, high] = division.width;
            within("width", low, 0.0..=1000.0)?;
            if low > high {
                return Err(RulesError::new("width", "must give the lesser value first"));
            }
            share("share", division.share)?;
            each("bands", &division.bands, |band| match band.depth {
                Depth::House(metres) => within("depth.house", metres, 0.0..=200.0),
                Depth::Metres(metres) => within("depth.metres", metres, 0.0..=200.0),
                Depth::Share(of) => share("depth.share", of),
                Depth::Rest => Ok(()),
            })
        })?;
        within("leastPart", self.least_part, 0.5..=50.0)?;
        within("steepRise", self.steep_rise, 0.0..=100.0)?;
        self.boundaries
            .check()
            .map_err(|error| error.inside("boundaries"))
    }
}

impl BoundaryRules {
    fn check(&self) -> Checked {
        within("inset", self.inset, 0.0..=5.0)?;
        within("hedgeInset", self.hedge_inset, 0.0..=5.0)?;
        within("gate", self.gate, 0.0..=20.0)?;
        within("fieldGate", self.field_gate, 0.0..=20.0)?;
        within("spacing", self.spacing, 0.3..=20.0)?;
        share("share", self.share)?;
        span("grown", self.grown, 0.0..=1.0)?;
        share("coreWealth", self.core_wealth)?;
        each("rules", &self.rules, |rule| {
            span("wealth", rule.wealth, 0.0..=1.0)?;
            each("kinds", &rule.kinds, |(_, of)| share("", *of))
        })
    }
}

impl PlacementRule {
    fn check(&self) -> Checked {
        let placement = self.placement.check();
        placement.map_err(|error| error.inside("placement"))?;
        match self.context {
            Context::AlongFieldBorders {
                field,
                hedged,
                band,
            } => {
                within("context.alongFieldBorders.field", field, 5.0..=10_000.0)?;
                share("context.alongFieldBorders.hedged", hedged)?;
                within("context.alongFieldBorders.band", band, 0.0..=100.0)?;
            }
            Context::AlongForestEdge { reach } => {
                within("context.alongForestEdge.reach", reach, 0.0..=100.0)?;
            }
            Context::OnPlot(_) | Context::InPart(_) => {}
        }
        // The level that places it looks only there.
        let (fits, place) = match self.placement {
            Placement::House { .. } => (matches!(self.context, Context::OnPlot(_)), "onPlot"),
            Placement::Hedge { .. } => (
                matches!(
                    self.context,
                    Context::AlongFieldBorders { .. } | Context::AlongForestEdge { .. }
                ),
                "alongFieldBorders or alongForestEdge",
            ),
            _ => (matches!(self.context, Context::InPart(_)), "inPart"),
        };
        if !fits {
            return Err(RulesError::new(
                "context",
                format!("must be {place} for this placement"),
            ));
        }
        share("share", self.share)
    }
}

impl Placement {
    fn check(&self) -> Checked {
        match *self {
            Self::House { setback, path } => {
                for setback in setback {
                    within("house.setback", setback, 0.0..=50.0)?;
                }
                within("house.path", path, 0.0..=5.0)
            }
            Self::Hedge { grown } => span("hedge.grown", grown, 0.0..=1.0),
            Self::Lawn { fade } => within("lawn.fade", fade, 0.0..=20.0),
            Self::Beds {
                bed,
                walk,
                path,
                margin,
                surface: _,
                crop,
            } => {
                within("beds.bed", bed, 0.2..=20.0)?;
                within("beds.walk", walk, 0.0..=20.0)?;
                within("beds.path", path, 0.0..=5.0)?;
                within("beds.margin", margin, 0.0..=50.0)?;
                within("beds.crop", crop, 0.05..=10.0)
            }
            Self::Trees {
                kind: _,
                spacing,
                margin,
                most,
            } => {
                for spacing in spacing {
                    within("trees.spacing", spacing, 1.0..=f32::INFINITY)?;
                }
                within("trees.margin", margin, 0.0..=50.0)?;
                count("trees.most", most, 0..=64)
            }
            Self::Ground { surface: _, margin } => within("ground.margin", margin, 0.0..=50.0),
            Self::Props { .. } | Self::Flowers => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const MEDIEVAL: SettlementRules = SettlementRules::MEDIEVAL;

    #[test]
    fn the_rules_read_back_from_their_own_json_unchanged() {
        let text = serde_json::to_string_pretty(&MEDIEVAL).unwrap();
        assert_eq!(
            serde_json::from_str::<SettlementRules>(&text).unwrap(),
            MEDIEVAL
        );
        let read: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(MEDIEVAL.overridden(&read).unwrap(), MEDIEVAL);
        assert_eq!(MEDIEVAL.overridden(&json!({})).unwrap(), MEDIEVAL);
    }

    #[test]
    fn overrides_change_the_fields_they_give_and_replace_lists_whole() {
        let rules = MEDIEVAL
            .overridden(&json!({
                "roads": { "path": { "maxGrade": 0.2 } },
                "plots": { "boundaries": { "rules": [
                    { "edge": "field", "era": "medieval", "uses": ["pasture"],
                      "wealth": [0, 1], "kinds": [["dryStoneWall", 0.9]] },
                ] } },
                "placements": [{
                    "placement": { "trees": { "kind": "fruit", "spacing": [null, 6],
                                              "margin": 2, "most": 3 } },
                    "context": { "inPart": ["orchard"] },
                    "share": 1,
                }],
            }))
            .unwrap();
        let mut expected = MEDIEVAL;
        expected.roads.path.max_grade = 0.2;
        expected.plots.boundaries.rules = vec![BoundaryRule {
            edge: EdgeKind::Field,
            era: Era::Medieval,
            uses: vec![PlotUse::Pasture].into(),
            wealth: [0.0, 1.0],
            kinds: vec![(Boundary::DryStoneWall, 0.9)].into(),
        }]
        .into();
        expected.placements = vec![PlacementRule {
            placement: Placement::Trees {
                kind: TreeKind::Fruit,
                spacing: [f32::INFINITY, 6.0],
                margin: 2.0,
                most: 3,
            },
            context: Context::InPart(vec![PartUse::Orchard].into()),
            share: 1.0,
        }]
        .into();
        assert_eq!(rules, expected);
    }

    /// The default rules with `value` at JSON pointer `pointer`.
    fn with(pointer: &str, value: Value) -> Result<SettlementRules, RulesError> {
        let mut rules = serde_json::to_value(MEDIEVAL).unwrap();
        *rules.pointer_mut(pointer).unwrap() = value;
        MEDIEVAL.overridden(&rules)
    }

    #[test]
    fn a_wrong_value_is_refused_by_its_field() {
        for (pointer, value, field, problem) in [
            (
                "/kinds/0/green/radius",
                json!("wide"),
                "kinds[0].green.radius",
                "invalid type",
            ),
            (
                "/kinds/0/green/radius",
                json!(90),
                "kinds[0].green.radius",
                "half",
            ),
            ("/kinds/1/kind", json!("village"), "kinds[1].kind", "twice"),
            ("/kinds/1/kind", json!("farm"), "kinds[1].kind", "farm"),
            (
                "/kinds/0/plots/2/width",
                json!([9, 3]),
                "kinds[0].plots[2].width",
                "lesser",
            ),
            ("/region/cell", json!(0), "region.cell", "240 to 10000"),
            ("/region/density", json!(-1), "region.density", "0 or more"),
            (
                "/roads/maxLink",
                json!(2900),
                "roads.maxLink",
                "region.cell",
            ),
            ("/roads/path/step", json!(0), "roads.path.step", "2 to 50"),
            (
                "/suitability/flat",
                json!([1, 1]),
                "suitability.flat",
                "different",
            ),
            (
                "/ways/0/style/surfaces/0/0",
                json!(-1),
                "ways[0].style.surfaces[0]",
                "0 to 100",
            ),
            (
                "/plots/divisions/0/bands/0/depth",
                json!({ "share": 2 }),
                "plots.divisions[0].bands[0].depth.share",
                "0 to 1",
            ),
            (
                "/plots/boundaries/rules/0/kinds/1/1",
                json!(2),
                "plots.boundaries.rules[0].kinds[1]",
                "0 to 1",
            ),
            (
                "/placements/0/context",
                json!({ "inPart": ["yard"] }),
                "placements[0].context",
                "onPlot",
            ),
            (
                "/placements/4/placement/trees/spacing/0",
                json!(0),
                "placements[4].placement.trees.spacing",
                "1 or more",
            ),
        ] {
            let error = with(pointer, value).unwrap_err();
            assert_eq!(error.field, field, "{error}");
            assert!(error.problem.contains(problem), "{error}");
        }
        let unknown = MEDIEVAL
            .overridden(&json!({ "region": { "densty": 1 } }))
            .unwrap_err();
        assert!(unknown.field.starts_with("region"), "{unknown}");
        assert!(unknown.problem.contains("unknown field `densty`"));
        let whole = MEDIEVAL.overridden(&json!(7)).unwrap_err();
        assert_eq!(whole.inside("rules").field, "rules");
    }
}
