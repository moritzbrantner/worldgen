//! Which biome grows where, as data (#296): the climate thresholds that the
//! classifier and the relief blend both read, so the colour and the ground
//! change along the same line. JSON can change them: the Studio producer reads
//! overrides of [`BiomeRules::DEFAULT`] (`docs/studio-producer.md`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    Biome, Climate,
    noise::smoothstep,
    rules::{Checked, RulesError, overridden, within},
};

/// The climate each biome takes, in the units of [`Climate`]. The first that
/// fits wins, in this order: tundra, alpine, drylands, forest; the plains are
/// what is left.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BiomeRules {
    pub tundra: TundraRules,
    pub alpine: AlpineRules,
    pub drylands: DrylandsRules,
    pub forest: ForestRules,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TundraRules {
    /// Colder ground is tundra: higher for more of it.
    pub max_temperature: f32,
}

/// Ground above both is alpine: lower for more of it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AlpineRules {
    pub min_continentalness: f32,
    pub min_ruggedness: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DrylandsRules {
    /// Drier ground is drylands: higher for more of it.
    pub max_moisture: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ForestRules {
    /// Wetter ground is forest: lower for more of it. Between the drylands'
    /// moisture and this lie the plains.
    pub min_moisture: f32,
}

impl BiomeRules {
    /// Every world's own, and the only ones the page and the viewer draw.
    pub const DEFAULT: Self = Self {
        tundra: TundraRules {
            max_temperature: -0.28,
        },
        alpine: AlpineRules {
            min_continentalness: 0.22,
            min_ruggedness: -0.05,
        },
        drylands: DrylandsRules { max_moisture: -0.2 },
        forest: ForestRules { min_moisture: 0.12 },
    };

    /// These rules with the fields `overrides` gives in place of their own,
    /// checked.
    pub fn overridden(&self, overrides: &Value) -> Result<Self, RulesError> {
        let rules = overridden(self, overrides)?;
        Self::check(&rules)?;
        Ok(rules)
    }

    /// Checks that every threshold lies in its climate field's range, and that
    /// the drylands end before the forest starts, which [`Self::weights`]
    /// needs to give no biome less than nothing.
    pub fn check(&self) -> Checked {
        for (field, value) in [
            ("tundra.maxTemperature", self.tundra.max_temperature),
            ("alpine.minContinentalness", self.alpine.min_continentalness),
            ("alpine.minRuggedness", self.alpine.min_ruggedness),
            ("drylands.maxMoisture", self.drylands.max_moisture),
            ("forest.minMoisture", self.forest.min_moisture),
        ] {
            within(field, value, -1.0..=1.0)?;
        }
        if self.forest.min_moisture < self.drylands.max_moisture {
            return Err(RulesError::new(
                "forest.minMoisture",
                "must be at least drylands.maxMoisture",
            ));
        }
        Ok(())
    }

    /// The biome of `climate`.
    pub(crate) fn biome(&self, climate: Climate) -> Biome {
        if climate.temperature < self.tundra.max_temperature {
            Biome::Tundra
        } else if climate.continentalness > self.alpine.min_continentalness
            && climate.ruggedness > self.alpine.min_ruggedness
        {
            Biome::Alpine
        } else if climate.moisture < self.drylands.max_moisture {
            Biome::Drylands
        } else if climate.moisture > self.forest.min_moisture {
            Biome::Forest
        } else {
            Biome::Plains
        }
    }

    /// How much of each biome's relief the ground takes: the priorities of
    /// [`Self::biome`] with smooth falloff. Each gate takes a share of the
    /// remaining terrain so junctions retain unit total weight. Alpine relief
    /// needs a wider transition because of its taller ridges.
    pub(crate) fn weights(&self, c: Climate) -> [(Biome, f32); 5] {
        let gate = |value, edge, band| smoothstep(edge - band, edge + band, value);
        let warm = gate(c.temperature, self.tundra.max_temperature, 0.065);
        let alpine = warm
            * gate(c.continentalness, self.alpine.min_continentalness, 0.14)
            * gate(c.ruggedness, self.alpine.min_ruggedness, 0.14);
        let lowland = warm - alpine;
        let moist = gate(c.moisture, self.drylands.max_moisture, 0.065);
        let forest = gate(c.moisture, self.forest.min_moisture, 0.065);
        [
            (Biome::Tundra, 1. - warm),
            (Biome::Alpine, alpine),
            (Biome::Drylands, lowland * (1. - moist)),
            (Biome::Plains, lowland * (moist - forest)),
            (Biome::Forest, lowland * forest),
        ]
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{TerrainSurface, WorldConfig};

    const DEFAULT: BiomeRules = BiomeRules::DEFAULT;

    #[test]
    fn overrides_change_the_fields_they_give() {
        let text = serde_json::to_string(&DEFAULT).unwrap();
        let printed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(DEFAULT.overridden(&printed).unwrap(), DEFAULT);
        assert_eq!(DEFAULT.overridden(&json!({})).unwrap(), DEFAULT);

        let mut expected = DEFAULT;
        expected.alpine.min_ruggedness = 0.4;
        let over = json!({ "alpine": { "minRuggedness": 0.4 } });
        assert_eq!(DEFAULT.overridden(&over).unwrap(), expected);
    }

    #[test]
    fn a_wrong_value_is_refused_by_its_field() {
        for (over, field, problem) in [
            (
                json!({ "tundra": { "maxTemperature": 1.1 } }),
                "tundra.maxTemperature",
                "-1 to 1",
            ),
            (
                json!({ "alpine": { "minContinentalness": -2 } }),
                "alpine.minContinentalness",
                "-1 to 1",
            ),
            (
                json!({ "alpine": { "minRuggedness": "high" } }),
                "alpine.minRuggedness",
                "invalid type",
            ),
            (
                json!({ "drylands": { "maxMoisture": 0.2 } }),
                "forest.minMoisture",
                "at least drylands.maxMoisture",
            ),
            (json!({ "swamp": {} }), "swamp", "unknown field `swamp`"),
        ] {
            let error = DEFAULT.overridden(&over).unwrap_err();
            assert_eq!(error.field, field, "{error}");
            assert!(error.problem.contains(problem), "{error}");
        }
    }

    #[test]
    fn a_threshold_at_its_limit_gives_a_biome_all_the_ground_or_none() {
        let with = |over| {
            let rules = DEFAULT.overridden(&over).unwrap();
            TerrainSurface::new(WorldConfig::from_seed_text("green hills")).with_biomes(rules)
        };
        let tundra = |surface: &TerrainSurface| {
            (-20..20)
                .flat_map(|z| (-20..20).map(move |x| (x as f32 * 97.0, z as f32 * 97.0)))
                .filter(|&(x, z)| surface.sample(x, z).biome == Biome::Tundra)
                .count()
        };
        assert_eq!(
            tundra(&with(json!({ "tundra": { "maxTemperature": -1 } }))),
            0
        );
        assert_eq!(
            tundra(&with(json!({ "tundra": { "maxTemperature": 1 } }))),
            1600
        );
        let default = tundra(&with(json!({})));
        assert!((1..1600).contains(&default), "{default}");
    }

    #[test]
    fn the_river_keeps_its_course_and_level_under_other_rules() {
        let plain = TerrainSurface::new(WorldConfig::from_seed_text("green hills"));
        let cold = DEFAULT
            .overridden(&json!({ "tundra": { "maxTemperature": 0.3 } }))
            .unwrap();
        let cold = plain.clone().with_biomes(cold);
        let mut moved = 0;
        for z in (-1200..1200).step_by(40).map(|z| z as f32) {
            let x = plain.river_axis_x(z);
            assert_eq!(x, cold.river_axis_x(z));
            assert_eq!(plain.water(x, z), cold.water(x, z));
            moved += u32::from(plain.height(x + 120.0, z) != cold.height(x + 120.0, z));
        }
        assert!(moved > 0, "the ground beside it follows the rules");
    }
}
