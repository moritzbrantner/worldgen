//! The request document (`docs/studio-producer.md`), checked while it is read.

use serde::{Deserialize, Deserializer, de::Error};
use serde_json::Value;
use worldgen_core::{
    BiomeRules, MapGrid, SeedSpec, SeededWorld, SettlementRules, TerrainSurface, WorldConfig,
    settlements::Bounds,
};

pub const REQUEST_VERSION: u32 = 1;

/// Side of the chunks whose map tiles make the picture, metres: the page's
/// and the viewer's (`worldgen_runtime::CHUNK_SIZE`).
const CHUNK: f32 = 64.0;
/// Beyond it `f32` positions are coarser than a centimetre.
const MOST_CENTRE: f32 = 100_000.0;
/// About a minute of map tiles.
const MOST_HALF_EXTENT: f32 = 4096.0;
const LEAST_METRES_PER_PIXEL: f32 = 0.25;
const MOST_PIXELS: u64 = 20_000_000;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    version: u32,
    seed: Seed,
    area: Area,
    metres_per_pixel: f32,
    /// What to change of [`BiomeRules::DEFAULT`], as the rules' own JSON.
    biomes: Option<Value>,
    #[serde(default)]
    settlements: Settlements,
}

/// A text seed, as typed on the page, or a saved seed spec (`docs/seeds.md`).
#[derive(Debug)]
enum Seed {
    Text(String),
    Spec(SeedSpec),
}

impl<'de> Deserialize<'de> for Seed {
    /// By the value's type, so a wrong spec is reported as what is wrong with
    /// it, which an untagged enum does not.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Value::deserialize(deserializer)? {
            Value::String(text) => Ok(Self::Text(text)),
            spec @ Value::Object(_) => SeedSpec::deserialize(spec)
                .map(Self::Spec)
                .map_err(|error| D::Error::custom(format!("seed spec: {error}"))),
            _ => Err(D::Error::custom("seed is neither a text nor a seed spec")),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Area {
    /// World x and z, metres.
    centre: [f32; 2],
    /// From the centre to each side, metres.
    half_extent: f32,
}

/// The settlement rules' settings; the ones left out keep the world's own.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
struct Settlements {
    /// In place of the rules' own `region.density`.
    density: Option<f32>,
    /// What to change of [`SettlementRules::MEDIEVAL`], as the rules' own JSON.
    rules: Option<Value>,
}

impl Settlements {
    fn rules(&self) -> Result<SettlementRules, String> {
        let mut rules = SettlementRules::MEDIEVAL;
        if let Some(overrides) = &self.rules {
            rules = rules
                .overridden(overrides)
                .map_err(|error| error.inside("settlements.rules").to_string())?;
        }
        match self.density {
            Some(density) if density.is_finite() && density >= 0.0 => {
                Ok(rules.with_density(density))
            }
            Some(_) => Err("settlements.density must be 0 or more".into()),
            None => Ok(rules),
        }
    }
}

/// What a request asks for, ready to generate.
pub struct World {
    pub surface: TerrainSurface,
    pub rules: SettlementRules,
    /// The pixels of the minimap and the heightfield.
    pub grid: MapGrid,
}

impl Request {
    pub fn read(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|error| error.to_string())
    }

    pub fn world(&self) -> Result<World, String> {
        if self.version != REQUEST_VERSION {
            return Err(format!(
                "version {} is not supported; this producer reads version {REQUEST_VERSION}",
                self.version
            ));
        }
        let mut surface = match &self.seed {
            Seed::Text(text) => TerrainSurface::new(WorldConfig::from_seed_text(text)),
            Seed::Spec(spec) => SeededWorld::new(spec)
                .map_err(|error| format!("seed spec: {error}"))?
                .surface(),
        };
        if let Some(overrides) = &self.biomes {
            let rules = BiomeRules::DEFAULT
                .overridden(overrides)
                .map_err(|error| error.inside("biomes").to_string())?;
            surface = surface.with_biomes(rules);
        }
        Ok(World {
            surface,
            rules: self.settlements.rules()?,
            grid: self.grid()?,
        })
    }

    fn grid(&self) -> Result<MapGrid, String> {
        let Area {
            centre: [x, z],
            half_extent,
        } = self.area;
        let centres = -MOST_CENTRE..=MOST_CENTRE;
        if !(centres.contains(&x) && centres.contains(&z)) {
            return Err(format!(
                "area.centre must be within {MOST_CENTRE} m of the origin"
            ));
        }
        if !(half_extent > 0.0 && half_extent <= MOST_HALF_EXTENT) {
            return Err(format!(
                "area.halfExtent must be above 0 and at most {MOST_HALF_EXTENT} m"
            ));
        }
        let pixels = CHUNK / self.metres_per_pixel;
        if !(LEAST_METRES_PER_PIXEL..=CHUNK).contains(&self.metres_per_pixel)
            || pixels.fract() != 0.0
        {
            return Err(format!(
                "metresPerPixel must be {LEAST_METRES_PER_PIXEL} to {CHUNK} and divide a {CHUNK} m \
                 chunk into whole pixels, such as 1, 2 or 4"
            ));
        }
        let area = Bounds {
            min: [x - half_extent, z - half_extent],
            max: [x + half_extent, z + half_extent],
        };
        let grid = MapGrid::over(area, CHUNK, pixels as u32);
        if u64::from(grid.width()) * u64::from(grid.height()) > MOST_PIXELS {
            return Err(format!(
                "{} x {} pixels are more than {MOST_PIXELS}; raise metresPerPixel or shrink the area",
                grid.width(),
                grid.height()
            ));
        }
        Ok(grid)
    }
}
