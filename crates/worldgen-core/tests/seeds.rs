//! Acceptance tests of hierarchical seeds and scoped regeneration (#87).

use worldgen_core::{
    ArtifactKey, ArtifactStatus, Bounds, ChunkConfig, ChunkCoord, ImpactChange, Layer,
    RegenerationScope, ReviewError, ReviewLedger, Scale, SeedNode, SeedOrigin, SeedSpec,
    SeedSpecError, SeedTree, SeedValue, SeededWorld, WorldConfig, derive_seed, generate_chunk,
    plan_regeneration, preview_impact,
};

const STEP: u32 = 16;

/// A continent with two regions far from each other, the river strip and any
/// shared lake cell; region `a` has a subregion.
fn spec() -> SeedSpec {
    SeedSpec::world("world", 0x5eed_0001).with_child(
        SeedNode::area(
            "west",
            Scale::Continent,
            Bounds::new([0, -2048], [4096, 2048]),
        )
        .with_child(
            SeedNode::area("a", Scale::Region, Bounds::new([1024, 0], [1280, 256])).with_child(
                SeedNode::area(
                    "a-north",
                    Scale::Subregion,
                    Bounds::new([1024, 0], [1152, 128]),
                ),
            ),
        )
        .with_child(SeedNode::area(
            "b",
            Scale::Region,
            Bounds::new([2048, 0], [2304, 256]),
        )),
    )
}

fn node_mut<'a>(node: &'a mut SeedNode, id: &str) -> Option<&'a mut SeedNode> {
    if node.id == id {
        return Some(node);
    }
    node.children
        .iter_mut()
        .find_map(|child| node_mut(child, id))
}

fn edit(mut spec: SeedSpec, id: &str, change: impl FnOnce(&mut SeedNode)) -> SeedSpec {
    change(node_mut(&mut spec.world, id).expect("node exists"));
    spec
}

fn tree(spec: &SeedSpec) -> SeedTree {
    SeedTree::resolve(spec).expect("valid spec")
}

fn world(spec: &SeedSpec) -> SeededWorld {
    SeededWorld::new(spec).expect("valid spec")
}

fn digest(world: &SeededWorld, node: &str, layer: Layer) -> u64 {
    world
        .artifact_digest(&ArtifactKey::new(node, layer), STEP)
        .unwrap()
}

fn fingerprint(tree: &SeedTree, node: &str, layer: Layer) -> u64 {
    tree.fingerprint(node, layer).unwrap().0
}

#[test]
fn derivation_is_stable_across_builds() {
    // Golden values: a change here re-seeds every saved world.
    assert_eq!(derive_seed(0x5eed_0001, "layer", "terrain"), 0xb466_9a1c);
    assert_eq!(derive_seed(0x5eed_0001, "node", "west"), 0x8bb8_bf0a);
    assert_eq!(derive_seed(0, "node", ""), 0x8fc3_5eba);
    let tree = tree(&spec());
    let a = tree.node("a").unwrap();
    assert_eq!(a.layer(Layer::Terrain).value, 0x5569_10f5);
    assert_eq!(
        fingerprint(&tree, "a", Layer::Scatter),
        0xd802_cdf7_2397_7c9b
    );
}

#[test]
fn resolution_ignores_enumeration_order() {
    let mut reordered = spec();
    reordered.world.children[0].children.reverse();
    assert_ne!(reordered, spec());
    assert_eq!(tree(&reordered), tree(&spec()));
    assert_eq!(
        tree(&reordered).fingerprints(),
        tree(&spec()).fingerprints()
    );
    let order: Vec<_> = tree(&reordered)
        .nodes()
        .iter()
        .map(|node| node.id.clone())
        .collect();
    assert_eq!(order, ["world", "west", "a", "a-north", "b"]);
}

#[test]
fn explicit_overrides_apply_at_every_scale() {
    let pinned = edit(spec(), "west", |node| node.seed = Some(SeedValue(11)));
    let pinned = edit(pinned, "a", |node| {
        node.layers.insert(Layer::Ecology, SeedValue(22));
    });
    let pinned = edit(pinned, "a-north", |node| node.seed = Some(SeedValue(33)));
    let tree = tree(&pinned);

    let west = tree.node("west").unwrap();
    assert_eq!(
        (west.seed.value, west.seed.origin),
        (11, SeedOrigin::Pinned)
    );
    assert_eq!(
        west.layer(Layer::Terrain).value,
        derive_seed(11, "layer", "terrain")
    );
    let a = tree.node("a").unwrap();
    assert_eq!(a.layer(Layer::Ecology).value, 22);
    assert_eq!(a.layer(Layer::Ecology).origin, SeedOrigin::Pinned);
    assert_eq!(a.seed.origin, SeedOrigin::Derived);
    assert_eq!(
        a.layer(Layer::Terrain).value,
        derive_seed(west.layer(Layer::Terrain).value, "node", "a")
    );
    let north = tree.node("a-north").unwrap();
    assert_eq!(north.seed.value, 33);
    assert_eq!(
        north.layer(Layer::Ecology).value,
        derive_seed(33, "layer", "ecology")
    );

    // The subregion's pin survives an upstream change: its seeds stay put.
    let upstream = edit(pinned.clone(), "west", |node| {
        node.seed = Some(SeedValue(12))
    });
    let moved = SeedTree::resolve(&upstream).unwrap();
    assert_eq!(moved.node("a-north").unwrap().layers, north.layers);
    assert_ne!(moved.node("a").unwrap().layers, a.layers);
}

#[test]
fn a_sibling_change_leaves_the_other_sibling_unchanged() {
    let before = spec();
    let after = edit(spec(), "a", |node| node.seed = Some(SeedValue(7)));
    let (old, new) = (world(&before), world(&after));
    for layer in Layer::ALL {
        assert_eq!(
            fingerprint(old.tree(), "b", layer),
            fingerprint(new.tree(), "b", layer),
            "{layer}"
        );
        assert_eq!(
            digest(&old, "b", layer),
            digest(&new, "b", layer),
            "{layer}"
        );
        assert_ne!(
            fingerprint(old.tree(), "a", layer),
            fingerprint(new.tree(), "a", layer)
        );
    }
    assert_ne!(
        digest(&old, "a", Layer::Terrain),
        digest(&new, "a", Layer::Terrain)
    );
}

#[test]
fn a_layer_pin_changes_only_that_layer_and_its_downstream() {
    let base = world(&spec());
    let ecology = world(&edit(spec(), "a", |node| {
        node.layers.insert(Layer::Ecology, SeedValue(99));
    }));
    for layer in [Layer::Terrain, Layer::Erosion] {
        assert_eq!(
            fingerprint(base.tree(), "a", layer),
            fingerprint(ecology.tree(), "a", layer)
        );
        assert_eq!(digest(&base, "a", layer), digest(&ecology, "a", layer));
    }
    for layer in [Layer::Ecology, Layer::Scatter] {
        assert_ne!(
            fingerprint(base.tree(), "a", layer),
            fingerprint(ecology.tree(), "a", layer)
        );
    }
    assert_ne!(
        digest(&base, "a", Layer::Ecology),
        digest(&ecology, "a", Layer::Ecology)
    );

    // Scatter is cosmetic: the same instances stand in the same places.
    let scatter = world(&edit(spec(), "a", |node| {
        node.layers.insert(Layer::Scatter, SeedValue(99));
    }));
    let changed: Vec<_> = Layer::ALL
        .into_iter()
        .filter(|layer| {
            fingerprint(base.tree(), "a", *layer) != fingerprint(scatter.tree(), "a", *layer)
        })
        .collect();
    assert_eq!(changed, [Layer::Scatter]);
    assert_eq!(
        digest(&base, "a", Layer::Ecology),
        digest(&scatter, "a", Layer::Ecology)
    );
    assert_ne!(
        digest(&base, "a", Layer::Scatter),
        digest(&scatter, "a", Layer::Scatter)
    );
}

#[test]
fn preview_lists_the_impacted_descendants_and_layers() {
    let before = tree(&spec());
    let after = tree(&edit(spec(), "a", |node| node.seed = Some(SeedValue(7))));
    let impact = preview_impact(&before, &after);
    let mut nodes: Vec<_> = impact.iter().map(|entry| entry.key.node.as_str()).collect();
    nodes.dedup();
    // The region, its subregion and the areas enclosing it, not its sibling.
    assert_eq!(nodes, ["a", "a-north", "west", "world"]);
    assert!(
        impact
            .iter()
            .all(|entry| entry.change == ImpactChange::Changed)
    );
    assert_eq!(impact.len(), 4 * Layer::ALL.len());

    let removed = tree(&edit(spec(), "a", |node| node.children.clear()));
    let impact = preview_impact(&before, &removed);
    assert!(impact.iter().any(
        |entry| entry.key == ArtifactKey::new("a-north", Layer::Terrain)
            && entry.change == ImpactChange::Removed
    ));
}

#[test]
fn borders_and_rivers_stay_continuous_between_different_seeds() {
    // Two neighbours across x = 0, which the river crosses, with unrelated seeds.
    let split = SeedSpec::world("world", 0x5eed_0001)
        .with_child(
            SeedNode::area("w", Scale::Region, Bounds::new([-512, -2048], [0, 2048]))
                .with_seed(1)
                .with_layer_seed(Layer::Erosion, 2),
        )
        .with_child(
            SeedNode::area("e", Scale::Region, Bounds::new([0, -2048], [512, 2048]))
                .with_seed(3)
                .with_layer_seed(Layer::Erosion, 4),
        );
    let surface = world(&split).surface();
    let plain = world(&SeedSpec::world("world", 0x5eed_0001)).surface();
    let mut river_rows = 0;
    for row in -400..400 {
        let z = row as f32 * 5.0;
        // On the border both sides take the parent's relief: no crack.
        assert_eq!(surface.natural_height(0.0, z), plain.natural_height(0.0, z));
        let step = surface.natural_height(0.01, z) - surface.natural_height(-0.01, z);
        assert!(step.abs() < 0.02, "jump {step} at z {z}");
        // No lake reaches |x| < 34, so water at the border is the river: one
        // surface on both sides.
        let (west, east) = (surface.water(-0.5, z), surface.water(0.5, z));
        if west.is_wet() && east.is_wet() {
            river_rows += 1;
            assert_eq!(west.surface, east.surface, "z {z}");
        }
        assert_eq!(west.is_wet(), plain.water(-0.5, z).is_wet());
    }
    assert!(river_rows > 0);
    // Away from the border the seeds do differ.
    assert_ne!(
        surface.natural_height(-256.0, 0.0),
        plain.natural_height(-256.0, 0.0)
    );
}

#[test]
fn offline_outputs_repeat() {
    let json = serde_json::to_string(&spec()).unwrap();
    let mut reordered = spec();
    reordered.world.children[0].children.reverse();
    let (first, second) = (
        world(&serde_json::from_str(&json).unwrap()),
        world(&reordered),
    );
    for layer in Layer::ALL {
        assert_eq!(
            digest(&first, "a-north", layer),
            digest(&second, "a-north", layer)
        );
    }
    let config = ChunkConfig::new(64.0, 16).unwrap();
    for coord in [ChunkCoord::new(17, 2), ChunkCoord::new(0, 0)] {
        assert_eq!(
            first.generate_chunk(coord, config).unwrap(),
            second.generate_chunk(coord, config).unwrap()
        );
    }
}

#[test]
fn a_single_seed_spec_generates_the_single_seed_world() {
    let config = WorldConfig::from_seed_text("same seed");
    let seeded = world(&SeedSpec::from_world_config(config));
    let chunk = ChunkConfig::new(64.0, 16).unwrap();
    for coord in [
        ChunkCoord::new(0, 0),
        ChunkCoord::new(-3, 5),
        ChunkCoord::new(6, 3),
    ] {
        assert_eq!(
            seeded.generate_chunk(coord, chunk).unwrap(),
            generate_chunk(config, coord, chunk).unwrap()
        );
    }
}

#[test]
fn scoped_regeneration_never_replaces_accepted_output() {
    let before = tree(&spec());
    let mut ledger = ReviewLedger::new();
    let plan = plan_regeneration(&before, &ledger, &RegenerationScope::default()).unwrap();
    assert!(
        plan.entries
            .iter()
            .all(|entry| entry.status == ArtifactStatus::New)
    );
    for candidate in plan.candidates().cloned().collect::<Vec<_>>() {
        ledger.accept(&candidate).unwrap();
    }
    let ecology = ArtifactKey::new("a-north", Layer::Ecology);
    ledger.lock(&ecology).unwrap();

    // Re-seed region a; regenerate only its terrain.
    let after = tree(&edit(spec(), "a", |node| node.seed = Some(SeedValue(7))));
    let scope = RegenerationScope {
        nodes: vec!["a".into()],
        layers: vec![Layer::Terrain],
    };
    let saved = ledger.clone();
    let plan = plan_regeneration(&after, &ledger, &scope).unwrap();
    assert_eq!(ledger, saved, "planning never writes");

    let candidates: Vec<_> = plan
        .candidates()
        .map(|candidate| candidate.key.to_string())
        .collect();
    assert_eq!(candidates, ["a/terrain", "a-north/terrain"]);
    let entry = |key: &ArtifactKey| plan.entries.iter().find(|entry| &entry.key == key).unwrap();
    assert_eq!(
        entry(&ArtifactKey::new("a", Layer::Erosion)).status,
        ArtifactStatus::Stale
    );
    assert_eq!(entry(&ecology).status, ArtifactStatus::LockedConflict);
    assert_eq!(
        entry(&ArtifactKey::new("b", Layer::Terrain)).status,
        ArtifactStatus::Current
    );
    let outside: Vec<_> = plan
        .impacted_outside_scope()
        .map(|entry| entry.key.to_string())
        .collect();
    assert!(outside.contains(&"a/erosion".to_owned()));
    assert!(outside.contains(&"world/terrain".to_owned()));
    assert!(!outside.iter().any(|key| key.starts_with("b/")));
    assert_eq!(
        plan.conflicts()
            .map(|entry| entry.key.clone())
            .collect::<Vec<_>>(),
        std::slice::from_ref(&ecology)
    );

    // Accepting a reviewed candidate changes only that artifact.
    let candidate = plan
        .candidates()
        .find(|candidate| candidate.key == ArtifactKey::new("a", Layer::Terrain))
        .unwrap()
        .clone();
    ledger.accept(&candidate).unwrap();
    let changed: Vec<_> = ledger
        .artifacts
        .iter()
        .zip(&saved.artifacts)
        .filter(|(now, was)| now != was)
        .map(|(now, _)| now.key())
        .collect();
    assert_eq!(changed, std::slice::from_ref(&candidate.key));

    // A locked artifact is reconciled explicitly, never replaced in passing.
    let everything = plan_regeneration(&after, &ledger, &RegenerationScope::default()).unwrap();
    let locked = everything
        .candidates()
        .find(|candidate| candidate.key == ecology)
        .unwrap()
        .clone();
    assert_eq!(
        ledger.accept(&locked),
        Err(ReviewError::Locked(ecology.clone()))
    );
    ledger.unlock(&ecology).unwrap();
    ledger.accept(&locked).unwrap();
    assert_eq!(
        ledger.get(&ecology).unwrap().fingerprint,
        locked.fingerprint
    );
}

#[test]
fn a_pinned_seed_is_not_a_frozen_result() {
    let pinned = edit(spec(), "b", |node| node.seed = Some(SeedValue(5)));
    let shared = edit(pinned.clone(), "world", |node| {
        node.layers.insert(Layer::Terrain, SeedValue(6));
    });
    let (old, new) = (tree(&pinned), tree(&shared));
    assert_eq!(old.node("b").unwrap().layers, new.node("b").unwrap().layers);
    // The shared world context under b changed, so its output must be reviewed.
    assert_ne!(
        fingerprint(&old, "b", Layer::Terrain),
        fingerprint(&new, "b", Layer::Terrain)
    );
    let (old, new) = (world(&pinned), world(&shared));
    assert_ne!(
        digest(&old, "b", Layer::Terrain),
        digest(&new, "b", Layer::Terrain)
    );
}

#[test]
fn invalid_specs_are_rejected() {
    let region = |id: &str, min: [i32; 2], max: [i32; 2]| {
        SeedNode::area(id, Scale::Region, Bounds::new(min, max))
    };
    let world = || SeedSpec::world("world", 1);
    let cases: Vec<(SeedSpec, SeedSpecError)> = vec![
        (
            SeedSpec {
                version: 2,
                ..world()
            },
            SeedSpecError::UnsupportedVersion(2),
        ),
        (
            edit(world(), "world", |node| node.seed = None),
            SeedSpecError::MissingWorldSeed,
        ),
        (
            edit(world(), "world", |node| node.scale = Scale::Region),
            SeedSpecError::RootNotWorld,
        ),
        (
            edit(world(), "world", |node| {
                node.bounds = Some(Bounds::new([0, 0], [1, 1]))
            }),
            SeedSpecError::WorldBounds,
        ),
        (
            world().with_child(region("", [0, 0], [1, 1])),
            SeedSpecError::InvalidId(String::new()),
        ),
        (
            world().with_child(region("Upper", [0, 0], [1, 1])),
            SeedSpecError::InvalidId("Upper".into()),
        ),
        (
            world().with_child(region("a b", [0, 0], [1, 1])),
            SeedSpecError::InvalidId("a b".into()),
        ),
        (
            world().with_child(region("-a", [0, 0], [1, 1])),
            SeedSpecError::InvalidId("-a".into()),
        ),
        (
            world().with_child(region(&"a".repeat(65), [0, 0], [1, 1])),
            SeedSpecError::InvalidId("a".repeat(65)),
        ),
        (
            world()
                .with_child(region("a", [0, 0], [1, 1]))
                .with_child(region("a", [5, 5], [6, 6])),
            SeedSpecError::DuplicateId("a".into()),
        ),
        (
            world().with_child(region("world", [0, 0], [1, 1])),
            SeedSpecError::DuplicateId("world".into()),
        ),
        (
            world().with_child(region("a", [0, 0], [10, 10]).with_child(region(
                "b",
                [0, 0],
                [5, 5],
            ))),
            SeedSpecError::ScaleOrder {
                node: "b".into(),
                parent: "a".into(),
            },
        ),
        (
            world().with_child(SeedNode {
                bounds: None,
                ..region("a", [0, 0], [1, 1])
            }),
            SeedSpecError::MissingBounds("a".into()),
        ),
        (
            world().with_child(region("a", [0, 0], [0, 1])),
            SeedSpecError::InvalidBounds("a".into()),
        ),
        (
            world().with_child(region("a", [0, 0], [10, 10]).with_child(SeedNode::area(
                "b",
                Scale::Subregion,
                Bounds::new([5, 5], [11, 6]),
            ))),
            SeedSpecError::OutsideParent {
                node: "b".into(),
                parent: "a".into(),
            },
        ),
        (
            world()
                .with_child(region("b", [5, 5], [15, 15]))
                .with_child(region("a", [0, 0], [10, 10])),
            SeedSpecError::Overlap {
                first: "a".into(),
                second: "b".into(),
            },
        ),
    ];
    for (spec, error) in cases {
        assert_eq!(SeedTree::resolve(&spec), Err(error));
    }
    // Touching edges are neighbours, not an overlap.
    let neighbours = world()
        .with_child(region("a", [0, 0], [10, 10]))
        .with_child(region("b", [10, 0], [20, 10]));
    assert!(SeedTree::resolve(&neighbours).is_ok());

    let unknown = RegenerationScope {
        nodes: vec!["nowhere".into()],
        layers: Vec::new(),
    };
    assert_eq!(
        plan_regeneration(&tree(&spec()), &ReviewLedger::new(), &unknown),
        Err(ReviewError::Spec(SeedSpecError::UnknownNode(
            "nowhere".into()
        )))
    );
}

#[test]
fn serialization_is_versioned_and_round_trips() {
    let spec = edit(spec(), "a", |node| {
        node.layers.insert(Layer::Scatter, SeedValue(0x8f2a_1c03));
    });
    let json = serde_json::to_value(&spec).unwrap();
    assert_eq!(json["version"], 1);
    assert_eq!(json["world"]["seed"], 0x5eed_0001);
    assert_eq!(
        json["world"]["children"][0]["children"][0]["layers"]["scatter"],
        0x8f2a_1c03_u32
    );
    assert_eq!(serde_json::from_value::<SeedSpec>(json).unwrap(), spec);

    // The MMORPG fixture writes seeds as hexadecimal strings.
    let fixture: SeedSpec = serde_json::from_str(
        r#"{"version":1,"world":{"id":"world","scale":"world","seed":"0x0c0ffee0",
            "children":[{"id":"greyhaven","scale":"region","seed":"0x00a1b2c3",
            "bounds":{"min":[0,0],"max":[100,100]}}]}}"#,
    )
    .unwrap();
    assert_eq!(fixture.world.seed, Some(SeedValue(0x0c0f_fee0)));
    assert!(
        serde_json::from_str::<SeedSpec>(
            r#"{"version":1,"world":{"id":"w","scale":"world","seed":1,"extra":0}}"#
        )
        .is_err()
    );

    let mut ledger = ReviewLedger::new();
    let plan = plan_regeneration(&tree(&spec), &ledger, &RegenerationScope::default()).unwrap();
    ledger.accept(plan.candidates().next().unwrap()).unwrap();
    ledger.lock(&ledger.artifacts[0].key()).unwrap();
    let text = serde_json::to_string(&ledger).unwrap();
    assert!(text.contains(r#""fingerprint":"0x"#) && text.contains(r#""locked":true"#));
    assert_eq!(serde_json::from_str::<ReviewLedger>(&text).unwrap(), ledger);
    let future = ReviewLedger {
        version: 2,
        ..ledger
    };
    assert_eq!(
        plan_regeneration(&tree(&spec), &future, &RegenerationScope::default()),
        Err(ReviewError::UnsupportedVersion(2))
    );
}
