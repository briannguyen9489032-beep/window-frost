use super::*;
use wf_core::WindowSurface;

fn static_sim_config() -> SimConfig {
    SimConfig {
        auto_spawn: false,
        ..SimConfig::default()
    }
}

fn monitor_1080p() -> Rect {
    Rect::new(0, 0, 1920, 1080)
}

#[test]
fn occlusion_partial_cover() {
    let front = WindowSurface {
        id: WindowId(1),
        rect: Rect::new(30, 10, 70, 80),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    let back = WindowSurface {
        id: WindowId(2),
        rect: Rect::new(0, 40, 100, 200),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    let scene = Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![front, back],
        cursor: None,
    };
    let ledges = compute_exposed_ledges(&scene);
    assert_eq!(
        ledges,
        vec![
            ExposedLedge {
                owner: WindowId(1),
                z_index: 0,
                x0: 30,
                x1: 70,
                y: 10,
                max_height: 10,
            },
            ExposedLedge {
                owner: WindowId(2),
                z_index: 1,
                x0: 0,
                x1: 30,
                y: 40,
                max_height: DEFAULT_MAX_DRIFT_HEIGHT,
            },
            ExposedLedge {
                owner: WindowId(2),
                z_index: 1,
                x0: 70,
                x1: 100,
                y: 40,
                max_height: DEFAULT_MAX_DRIFT_HEIGHT,
            },
        ]
    );
}

#[test]
fn occlusion_full_cover_and_swapped_order() {
    let cover = WindowSurface {
        id: WindowId(1),
        rect: Rect::new(0, 10, 100, 100),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    let back = WindowSurface {
        id: WindowId(2),
        rect: Rect::new(10, 40, 90, 90),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };

    let covered_scene = Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![cover, back],
        cursor: None,
    };
    let ledges = compute_exposed_ledges(&covered_scene);
    assert_eq!(
        ledges,
        vec![ExposedLedge {
            owner: WindowId(1),
            z_index: 0,
            x0: 0,
            x1: 100,
            y: 10,
            max_height: 10,
        }]
    );

    let swapped_scene = Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![back, cover],
        cursor: None,
    };
    let swapped_ledges = compute_exposed_ledges(&swapped_scene);
    assert_eq!(
        swapped_ledges,
        vec![
            ExposedLedge {
                owner: WindowId(2),
                z_index: 0,
                x0: 10,
                x1: 90,
                y: 40,
                max_height: DEFAULT_MAX_DRIFT_HEIGHT,
            },
            ExposedLedge {
                owner: WindowId(1),
                z_index: 1,
                x0: 0,
                x1: 100,
                y: 10,
                max_height: 10,
            },
        ]
    );
}

#[test]
fn occlusion_occluder_only_blocks_without_settling() {
    let occluder = WindowSurface {
        id: WindowId(10),
        rect: Rect::new(20, 0, 60, 100),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: false,
    };
    let target = WindowSurface {
        id: WindowId(11),
        rect: Rect::new(0, 40, 100, 200),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    let scene = Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![occluder, target],
        cursor: None,
    };
    let ledges = compute_exposed_ledges(&scene);
    assert_eq!(
        ledges,
        vec![
            ExposedLedge {
                owner: WindowId(11),
                z_index: 1,
                x0: 0,
                x1: 20,
                y: 40,
                max_height: DEFAULT_MAX_DRIFT_HEIGHT,
            },
            ExposedLedge {
                owner: WindowId(11),
                z_index: 1,
                x0: 60,
                x1: 100,
                y: 40,
                max_height: DEFAULT_MAX_DRIFT_HEIGHT,
            },
        ]
    );
}

#[test]
fn occlusion_monitor_gap_and_negative_x() {
    let left = Rect::new(-1920, 0, 0, 1080);
    let right = Rect::new(200, 0, 2120, 1080);
    let wide = WindowSurface {
        id: WindowId(5),
        rect: Rect::new(-100, 50, 300, 400),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    let scene = Scene {
        monitors: vec![left, right],
        surfaces: vec![wide],
        cursor: None,
    };
    let ledges = compute_exposed_ledges(&scene);
    assert_eq!(
        ledges,
        vec![
            ExposedLedge {
                owner: WindowId(5),
                z_index: 0,
                x0: -100,
                x1: 0,
                y: 50,
                max_height: DEFAULT_MAX_DRIFT_HEIGHT,
            },
            ExposedLedge {
                owner: WindowId(5),
                z_index: 0,
                x0: 200,
                x1: 300,
                y: 50,
                max_height: DEFAULT_MAX_DRIFT_HEIGHT,
            },
        ]
    );
}

fn test_flake(x: f32, y: f32) -> Flake {
    Flake::basic(x, y, 2.5, 0, 255)
}

#[test]
fn swept_flake_hits_once_right_endpoint_misses_and_frontmost_tiebreak() {
    let mut sim = Simulation::with_config(42, static_sim_config());
    let front = WindowSurface {
        id: WindowId(1),
        rect: Rect::new(10, 100, 60, 200),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    let back = WindowSurface {
        id: WindowId(2),
        rect: Rect::new(50, 100, 120, 200),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![front, back],
        cursor: None,
    });

    // Flake sweeps directly across y=100 at x=55 (covered by front [10,60) at same y).
    sim.spawn_ambient_flake(test_flake(55.0, 95.0), 0.0, 120.0);
    sim.step(0.1);
    assert!(sim.owner_drift_mass(WindowId(1)) > 0);
    assert_eq!(sim.owner_drift_mass(WindowId(2)), 0);

    let mass_after_hit = sim.owner_drift_mass(WindowId(1));
    sim.step(0.1);
    assert_eq!(sim.owner_drift_mass(WindowId(1)), mass_after_hit);

    // Flake at exact right endpoint x=120 must miss back [60, 120).
    sim.spawn_ambient_flake(test_flake(120.0, 95.0), 0.0, 120.0);
    sim.step(0.1);
    assert_eq!(sim.owner_drift_mass(WindowId(2)), 0);
}

#[test]
fn move_and_resize_detach_once_at_old_coords_suspend_until_equal_and_age_out() {
    let mut sim = Simulation::with_config(7, static_sim_config());
    let win_id = WindowId(100);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id: win_id,
            rect: Rect::new(100, 100, 200, 300),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });

    sim.spawn_ambient_flake(test_flake(150.0, 95.0), 0.0, 120.0);
    sim.step(0.1);
    assert!(sim.owner_drift_mass(win_id) > 0);

    // Move window -> detaches once at old coords (y=100) and suspends settling.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id: win_id,
            rect: Rect::new(140, 120, 240, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(win_id), 0);
    assert!(sim.detached_count() > 0);
    assert!(
        sim.frame()
            .flakes
            .iter()
            .all(|f| (f.y - 100.0).abs() < 0.01 && f.x >= 148.0 && f.x <= 152.0)
    );

    // Flake cannot settle while window is marked moving.
    sim.spawn_ambient_flake(test_flake(190.0, 115.0), 0.0, 120.0);
    sim.step(0.1);
    assert_eq!(sim.owner_drift_mass(win_id), 0);

    // Another resize while moving does not duplicate detached snow.
    let detached_before_resize = sim.detached_count();
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id: win_id,
            rect: Rect::new(140, 120, 260, 340),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.detached_count(), detached_before_resize);

    // Age out detached flakes.
    for _ in 0..25 {
        sim.step(0.1);
    }
    assert_eq!(sim.detached_count(), 0);

    // Next equal snapshot re-enables settling.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id: win_id,
            rect: Rect::new(140, 120, 260, 340),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim.spawn_ambient_flake(test_flake(190.0, 115.0), 0.0, 120.0);
    sim.step(0.1);
    assert!(sim.owner_drift_mass(win_id) > 0);
}

#[test]
fn vanished_owner_purges_and_fresh_id_starts_empty() {
    let mut sim = Simulation::with_config(9, static_sim_config());
    let rect = Rect::new(200, 150, 320, 400);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id: WindowId(1),
            rect,
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim.spawn_ambient_flake(test_flake(250.0, 145.0), 0.0, 120.0);
    sim.step(0.1);
    assert!(sim.owner_drift_mass(WindowId(1)) > 0);

    // Window disappears (closed/minimized/cloaked).
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(WindowId(1)), 0);
    assert!(sim.frame().drifts.is_empty());

    // New WindowId at exact same coordinates starts empty.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id: WindowId(2),
            rect,
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(WindowId(2)), 0);
}

#[test]
fn newly_covered_cells_are_purged() {
    let mut sim = Simulation::with_config(11, static_sim_config());
    let back = WindowSurface {
        id: WindowId(1),
        rect: Rect::new(100, 200, 300, 400),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![back],
        cursor: None,
    });
    sim.spawn_ambient_flake(test_flake(150.0, 195.0), 0.0, 120.0);
    sim.spawn_ambient_flake(test_flake(250.0, 195.0), 0.0, 120.0);
    sim.step(0.1);
    assert!(sim.frame().drifts.iter().any(|d| d.x0 < 200));
    assert!(sim.frame().drifts.iter().any(|d| d.x0 >= 248));

    // Cover left half [100, 200) with a front window.
    let front = WindowSurface {
        id: WindowId(2),
        rect: Rect::new(100, 100, 200, 300),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: false,
    };
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![front, back],
        cursor: None,
    });
    assert!(!sim.frame().drifts.is_empty());
    assert!(sim.frame().drifts.iter().all(|d| d.x0 >= 248));
}

#[test]
fn paused_ticks_consume_zero_rng_and_resume_reconciles_snapshot() {
    let mut sim = Simulation::with_config(
        1234,
        SimConfig {
            min_flakes: 20,
            max_flakes: 40,
            ..SimConfig::default()
        },
    );
    let win = WindowSurface {
        id: WindowId(77),
        rect: Rect::new(100, 150, 300, 350),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![win],
        cursor: None,
    });
    sim.spawn_ambient_flake(test_flake(200.0, 145.0), 0.0, 120.0);
    sim.step(0.1);
    assert!(sim.owner_drift_mass(WindowId(77)) > 0);

    sim.set_paused(true);
    let rng_before = sim.rng_state();
    let flakes_before: Vec<Flake> = sim.frame().flakes.to_vec();

    for _ in 0..10 {
        sim.step(1.0 / 60.0);
    }
    assert_eq!(sim.rng_state(), rng_before);
    assert_eq!(sim.frame().flakes, flakes_before.as_slice());

    // Reconcile fresh snapshot without old window while paused, then resume.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![],
        cursor: None,
    });
    assert_eq!(sim.rng_state(), rng_before);
    assert!(sim.frame().drifts.is_empty());

    sim.set_paused(false);
    sim.step(1.0 / 60.0);
    assert!(sim.frame().drifts.is_empty());
}

#[test]
fn occlusion_clips_upward_drift_against_higher_z_windows() {
    let mut sim = Simulation::with_config(33, static_sim_config());
    let back = WindowSurface {
        id: WindowId(1),
        rect: Rect::new(0, 60, 120, 200),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![back],
        cursor: None,
    });

    // Build height >= 12 around x=20, x=55, x=90.
    for _ in 0..6 {
        sim.spawn_ambient_flake(test_flake(20.0, 55.0), 0.0, 120.0);
        sim.spawn_ambient_flake(test_flake(55.0, 55.0), 0.0, 120.0);
        sim.spawn_ambient_flake(test_flake(90.0, 55.0), 0.0, 120.0);
    }
    sim.step(0.1);
    assert!(sim.owner_drift_mass(WindowId(1)) >= 36);

    // Place higher-z foreground windows ending at bottom=60, 59, and 50.
    let fg_60 = WindowSurface {
        id: WindowId(2),
        rect: Rect::new(0, 0, 40, 60),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: false,
    };
    let fg_59 = WindowSurface {
        id: WindowId(3),
        rect: Rect::new(40, 0, 80, 59),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: false,
    };
    let fg_50 = WindowSurface {
        id: WindowId(4),
        rect: Rect::new(80, 0, 120, 50),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: false,
    };
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![fg_60, fg_59, fg_50, back],
        cursor: None,
    });

    let frame = sim.frame();
    for seg in frame.drifts {
        let heights = frame.drift_heights(seg).expect("valid drift contour");
        for (offset, &h) in heights.iter().enumerate() {
            let x = seg.x0 + offset as i32;
            if x < 40 {
                panic!("expected zero drift under bottom=60 foreground, got x={x}, h={h}");
            } else if x < 80 {
                assert!(
                    h <= 1,
                    "expected height <= 1 under bottom=59, got x={x}, h={h}"
                );
            } else {
                assert!(
                    h <= 10,
                    "expected height <= 10 under bottom=50, got x={x}, h={h}"
                );
            }
        }
    }

    // Additional flakes cannot exceed the clamped clearance caps.
    for _ in 0..8 {
        sim.spawn_ambient_flake(test_flake(55.0, 55.0), 0.0, 120.0);
        sim.spawn_ambient_flake(test_flake(90.0, 55.0), 0.0, 120.0);
    }
    sim.step(0.1);
    let frame = sim.frame();
    for seg in frame.drifts {
        let heights = frame.drift_heights(seg).expect("valid drift contour");
        for (offset, &h) in heights.iter().enumerate() {
            let x = seg.x0 + offset as i32;
            assert!(x >= 40);
            if x < 80 {
                assert!(h <= 1);
            } else {
                assert!(h <= 10);
            }
        }
    }
}

#[test]
fn occlusion_rejects_monitor_top_without_upper_monitor_and_preserves_vertical_seam() {
    let single_monitor = vec![monitor_1080p()];
    let at_top = WindowSurface {
        id: WindowId(1),
        rect: Rect::new(100, 0, 300, 200),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    let scene_top = Scene {
        monitors: single_monitor.clone(),
        surfaces: vec![at_top],
        cursor: None,
    };
    assert!(compute_exposed_ledges(&scene_top).is_empty());

    let mut sim = Simulation::with_config(44, static_sim_config());
    sim.apply_scene(scene_top);
    sim.spawn_ambient_flake(test_flake(200.0, -5.0), 0.0, 120.0);
    sim.step(0.1);
    assert_eq!(sim.owner_drift_mass(WindowId(1)), 0);

    // Window 4 px below monitor top gets clamped clearance of 4.
    let near_top = WindowSurface {
        id: WindowId(2),
        rect: Rect::new(100, 4, 300, 200),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    assert_eq!(
        compute_exposed_ledges(&Scene {
            monitors: single_monitor,
            surfaces: vec![near_top],
            cursor: None,
        }),
        vec![ExposedLedge {
            owner: WindowId(2),
            z_index: 0,
            x0: 100,
            x1: 300,
            y: 4,
            max_height: 4,
        }]
    );

    // Stacked monitors sharing y=0 seam preserve full vertical clearance across the seam.
    let stacked = vec![Rect::new(0, -1080, 1920, 0), monitor_1080p()];
    let scene_seam = Scene {
        monitors: stacked,
        surfaces: vec![at_top],
        cursor: None,
    };
    assert_eq!(
        compute_exposed_ledges(&scene_seam),
        vec![ExposedLedge {
            owner: WindowId(1),
            z_index: 0,
            x0: 100,
            x1: 300,
            y: 0,
            max_height: DEFAULT_MAX_DRIFT_HEIGHT,
        }]
    );
    sim.apply_scene(scene_seam);
    sim.spawn_ambient_flake(test_flake(200.0, -5.0), 0.0, 120.0);
    sim.step(0.1);
    assert!(sim.owner_drift_mass(WindowId(1)) > 0);
}

#[test]
fn occlusion_staggered_monitor_seam_requires_both_y_and_y_minus_1() {
    let upper = Rect::new(-100, -100, 100, 0);
    let lower = Rect::new(0, 0, 100, 100);
    let window = WindowSurface {
        id: WindowId(1),
        rect: Rect::new(-50, 0, 50, 50),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    let scene = Scene {
        monitors: vec![upper, lower],
        surfaces: vec![window],
        cursor: None,
    };
    assert_eq!(
        compute_exposed_ledges(&scene),
        vec![ExposedLedge {
            owner: WindowId(1),
            z_index: 0,
            x0: 0,
            x1: 50,
            y: 0,
            max_height: DEFAULT_MAX_DRIFT_HEIGHT,
        }]
    );
}

#[test]
fn occlusion_extreme_negative_foreground_bottom_does_not_overflow() {
    let monitor = Rect::new(0, 0, 1000, 1000);
    let foreground = WindowSurface {
        id: WindowId(1),
        rect: Rect::new(0, i32::MIN, 200, i32::MIN + 1),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: false,
    };
    let rear = WindowSurface {
        id: WindowId(2),
        rect: Rect::new(0, 257, 200, 500),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    let scene = Scene {
        monitors: vec![monitor],
        surfaces: vec![foreground, rear],
        cursor: None,
    };
    assert_eq!(
        compute_exposed_ledges(&scene),
        vec![ExposedLedge {
            owner: WindowId(2),
            z_index: 1,
            x0: 0,
            x1: 200,
            y: 257,
            max_height: DEFAULT_MAX_DRIFT_HEIGHT,
        }]
    );
}

#[test]
fn paused_window_move_purges_without_spawning_stale_detached_flakes() {
    let mut sim = Simulation::with_config(55, static_sim_config());
    let id = WindowId(1);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(100, 150, 300, 350),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim.spawn_ambient_flake(test_flake(200.0, 145.0), 0.0, 120.0);
    sim.step(0.1);
    assert!(sim.owner_drift_mass(id) > 0);

    sim.set_paused(true);
    let rng_before = sim.rng_state();
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(400, 260, 600, 460),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.detached_count(), 0);
    assert_eq!(sim.owner_drift_mass(id), 0);
    assert_eq!(sim.rng_state(), rng_before);
}

#[test]
fn bottom_edge_resize_preserves_top_edge_snow() {
    let mut sim = Simulation::with_config(66, static_sim_config());
    let id = WindowId(2);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(100, 150, 300, 350),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim.spawn_ambient_flake(test_flake(200.0, 145.0), 0.0, 120.0);
    sim.step(0.1);
    let mass_before = sim.owner_drift_mass(id);
    assert!(mass_before > 0);

    // Resize only the bottom edge; top edge snow stays intact without detaching.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(100, 150, 300, 500),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(id), mass_before);
    assert_eq!(sim.detached_count(), 0);
}

#[test]
fn mixed_resolution_monitors_weight_spawn_by_area_and_cull_per_column() {
    let small = Rect::new(0, 0, 1280, 720);
    let large_4k = Rect::new(1280, 0, 5120, 2160);
    let mut sim = Simulation::new(0xBEEF);
    sim.apply_scene(Scene {
        monitors: vec![small, large_4k],
        surfaces: vec![],
        cursor: None,
    });

    let mut on_small = 0usize;
    let mut on_large = 0usize;
    for f in sim.frame().flakes {
        if f.x < 1280.0 {
            on_small += 1;
        } else {
            on_large += 1;
        }
    }
    assert!(
        on_large > on_small * 4,
        "expected area-weighted 4K spawn > 4x 720p, got 4k={on_large}, 720p={on_small}"
    );

    for _ in 0..1500 {
        sim.step(1.0 / 60.0);
    }
    let invisible_below_short = sim
        .frame()
        .flakes
        .iter()
        .filter(|f| f.x >= 0.0 && f.x < 1280.0 && f.y > 740.0)
        .count();
    assert_eq!(invisible_below_short, 0);
}

#[test]
fn lateral_relaxation_smooths_pile_without_exceeding_clearance_cap() {
    let mut sim = Simulation::with_config(77, static_sim_config());
    let id = WindowId(3);
    let front = WindowSurface {
        id: WindowId(99),
        rect: Rect::new(100, 0, 300, 142), // leaves 8 px clearance above y=150
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: false,
    };
    let back = WindowSurface {
        id,
        rect: Rect::new(100, 150, 300, 400),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![front, back],
        cursor: None,
    });

    for _ in 0..12 {
        sim.spawn_ambient_flake(test_flake(200.0, 145.0), 0.0, 120.0);
    }
    sim.step(0.1);

    let frame = sim.frame();
    let segments = frame.drifts;
    assert!(!segments.is_empty());
    let total_cols: u32 = segments.iter().map(|s| s.contour_len).sum();
    assert!(total_cols >= 3);
    assert!(
        segments
            .iter()
            .flat_map(|s| frame.drift_heights(s).expect("valid contour"))
            .all(|&h| h <= 8)
    );
    // Relaxation spreads mass beyond the immediate hit column.
    let min_x = segments.iter().map(|s| s.x0).min().unwrap();
    let max_x = segments.iter().map(|s| s.x1()).max().unwrap();
    assert!(max_x - min_x > 6);
}

#[test]
fn pass_through_cohort_reaches_below_foreground_ledge() {
    let mut sim = Simulation::new(0x1234);
    let front = WindowSurface {
        id: WindowId(1),
        rect: Rect::new(100, 120, 900, 600),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![front],
        cursor: None,
    });
    for _ in 0..600 {
        sim.step(1.0 / 60.0);
    }
    let body_flakes = sim
        .frame()
        .flakes
        .iter()
        .filter(|f| f.x >= 120.0 && f.x <= 880.0 && f.y >= 150.0 && f.y <= 580.0)
        .count();
    assert!(
        body_flakes > 0,
        "expected pass-through flakes to drift across window body"
    );
}

#[test]
fn horizontal_monitor_gap_recycles_drifted_flakes() {
    let small = Rect::new(0, 0, 1280, 720);
    let large_4k = Rect::new(1400, 0, 5240, 2160);
    let mut sim = Simulation::new(0xBEEF);
    sim.apply_scene(Scene {
        monitors: vec![small, large_4k],
        surfaces: vec![],
        cursor: None,
    });

    for _ in 0..1500 {
        sim.step(1.0 / 60.0);
    }
    let gap_or_hidden = sim
        .frame()
        .flakes
        .iter()
        .filter(|f| {
            let in_dead_gap = f.x >= 1288.0 && f.x < 1392.0;
            let below_short = f.x >= 0.0 && f.x < 1280.0 && f.y > 740.0;
            in_dead_gap || below_short
        })
        .count();
    assert_eq!(gap_or_hidden, 0);
}

#[test]
fn occlusion_and_step_scale_cleanly_at_10_and_100_windows() {
    for count in [10usize, 100usize] {
        let mut sim = Simulation::new(42);
        let surfaces: Vec<WindowSurface> = (0..count)
            .map(|i| WindowSurface {
                id: WindowId((i + 1) as u64),
                rect: Rect::new(
                    50 + (i as i32 * 7) % 900,
                    80 + (i as i32 * 5) % 500,
                    450 + (i as i32 * 7) % 900,
                    400 + (i as i32 * 5) % 500,
                ),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            })
            .collect();
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces,
            cursor: None,
        });
        assert!(sim.exposed_ledges().len() <= count * (count + 1) / 2);
        sim.step(1.0 / 60.0);
    }

    // Adversarial fragmented 100-window scene: 50 vertical occluders slicing 50 non-overlapping rear rows.
    let mut fragmented = Simulation::new(99);
    let mut surfaces = Vec::with_capacity(100);
    for i in 0..50i32 {
        surfaces.push(WindowSurface {
            id: WindowId((i + 1) as u64),
            rect: Rect::new(100 + i * 30, 50, 115 + i * 30, 950),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: false,
        });
    }
    for i in 0..50i32 {
        let top = 100 + i * 16;
        surfaces.push(WindowSurface {
            id: WindowId((i + 51) as u64),
            rect: Rect::new(80, top, 1700, top + 12),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        });
    }
    fragmented.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces,
        cursor: None,
    });
    let ledges = fragmented.exposed_ledges();
    assert_eq!(ledges.len(), 2550);
    assert!(ledges.len() <= 100 * 101 / 2);
    let distinct_owners: HashSet<WindowId> = ledges.iter().map(|l| l.owner).collect();
    assert_eq!(distinct_owners.len(), 50);
    // No two ledges for the same owner overlap horizontally.
    for (i, a) in ledges.iter().enumerate() {
        for b in &ledges[(i + 1)..] {
            if a.owner == b.owner {
                assert!(a.x1 <= b.x0 || b.x1 <= a.x0);
            }
        }
    }
    fragmented.step(1.0 / 60.0);
}

#[test]
fn sweep_line_occlusion_matches_bruteforce_and_meets_200_window_budget() {
    use std::time::Instant;

    // Complex multi-monitor scene with vertical seam, overhang caps, and zero-clearance covers.
    let complex = Scene {
        monitors: vec![
            Rect::new(-1920, 0, 0, 1080),
            Rect::new(0, 0, 2560, 1440),
            Rect::new(0, 1440, 2560, 2520),
        ],
        surfaces: vec![
            WindowSurface {
                id: WindowId(1),
                rect: Rect::new(-100, 100, 150, 200),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: false,
            },
            WindowSurface {
                id: WindowId(2),
                rect: Rect::new(80, 120, 320, 194),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            },
            WindowSurface {
                id: WindowId(3),
                rect: Rect::new(260, 140, 520, 198),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: false,
            },
            WindowSurface {
                id: WindowId(4),
                rect: Rect::new(-200, 200, 700, 600),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            },
            WindowSurface {
                id: WindowId(5),
                rect: Rect::new(100, 1440, 600, 1800),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            },
        ],
        cursor: None,
    };
    let ledges = compute_exposed_ledges(&complex);

    // Brute-force per-column oracle for target WindowId(4) at y=200 across [-200, 700).
    for x in -200..700i32 {
        let mut oracle: u8 = if complex
            .monitors
            .iter()
            .any(|m| x >= m.left && x < m.right && 199 >= m.top && 200 < m.bottom)
        {
            let top = complex
                .monitors
                .iter()
                .filter(|m| x >= m.left && x < m.right && 199 >= m.top && 200 < m.bottom)
                .map(|m| m.top)
                .min()
                .unwrap_or(200);
            (200 - top).clamp(0, i32::from(DEFAULT_MAX_DRIFT_HEIGHT)) as u8
        } else {
            0
        };
        for front in &complex.surfaces[..3] {
            if x >= front.rect.left && x < front.rect.right {
                if front.rect.top <= 200 && front.rect.bottom >= 200 {
                    oracle = 0;
                } else if front.rect.bottom < 200 {
                    oracle = oracle.min((200 - front.rect.bottom) as u8);
                }
            }
        }
        let got = ledges
            .iter()
            .find(|l| l.owner == WindowId(4) && x >= l.x0 && x < l.x1)
            .map_or(0, |l| l.max_height);
        assert_eq!(got, oracle, "mismatch at x={x}");
    }

    // 200 overlapping windows scale cleanly within step-time budget.
    let mut sim = Simulation::new(77);
    let surfaces: Vec<WindowSurface> = (0..200)
        .map(|i| WindowSurface {
            id: WindowId((i + 1) as u64),
            rect: Rect::new(
                20 + (i * 9) % 1000,
                40 + (i * 6) % 700,
                600 + (i * 9) % 1000,
                500 + (i * 6) % 700,
            ),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        })
        .collect();
    let scene = Scene {
        monitors: vec![Rect::new(0, 0, 2560, 1440)],
        surfaces,
        cursor: None,
    };
    let start = Instant::now();
    sim.apply_scene(scene);
    sim.step(1.0 / 60.0);
    let elapsed = start.elapsed();
    let budget_ms = if cfg!(debug_assertions) { 500 } else { 50 };
    assert!(
        elapsed.as_millis() <= budget_ms,
        "200-window apply+step exceeded {budget_ms}ms budget: {elapsed:?}"
    );
}

#[test]
fn one_pixel_jitter_preserves_snow_while_two_pixel_drag_detaches() {
    let mut sim = Simulation::with_config(19, static_sim_config());
    let id = WindowId(55);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(100, 100, 200, 300),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim.spawn_ambient_flake(test_flake(150.0, 95.0), 0.0, 120.0);
    sim.step(0.1);
    let mass = sim.owner_drift_mass(id);
    assert!(mass > 0);

    // 1px jitter from anchor (100, 100) -> (101, 101) keeps snow with zero detached flakes.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(101, 101, 201, 301),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(id), mass);
    assert_eq!(sim.detached_count(), 0);

    // Jittering back to (100, 100) keeps snow.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(100, 100, 200, 300),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(id), mass);
    assert_eq!(sim.detached_count(), 0);

    // Two consecutive 1px steps reaching (102, 100) (2px from anchor) trigger real detach!
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(101, 100, 201, 300),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(id), mass);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(102, 100, 202, 300),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(id), 0);
    assert!(sim.detached_count() > 0);
}

#[test]
fn relaxation_crosses_cap_transition_without_leaking_across_occluded_gap() {
    let mut sim = Simulation::with_config(23, static_sim_config());
    // Target spans [100, 200) at y=200.
    // Overhang front window covers [130, 160) with bottom=196 -> clearance cap=4 on [130, 160).
    // Solid blocker covers [160, 175) with bottom=220 -> occluded gap cap=0 on [160, 175).
    let overhang = WindowSurface {
        id: WindowId(1),
        rect: Rect::new(130, 50, 160, 196),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: false,
    };
    let blocker = WindowSurface {
        id: WindowId(2),
        rect: Rect::new(160, 50, 175, 220),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: false,
    };
    let target = WindowSurface {
        id: WindowId(3),
        rect: Rect::new(100, 200, 200, 400),
        kind: wf_core::SurfaceKind::AppWindow,
        settle_edge: wf_core::Edge::Top,
        can_settle: true,
    };
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![overhang, blocker, target],
        cursor: None,
    });

    // Build a tall mound just left of the cap=18 -> cap=4 boundary (x=129) AND hit right next to the gap (x=159).
    for _ in 0..8 {
        sim.spawn_ambient_flake(test_flake(129.0, 195.0), 0.0, 120.0);
        sim.step(0.1);
    }
    // Columns in [130, 160) should receive relaxed snow across the cap transition without exceeding 4.
    let frame = sim.frame();
    let mut low_cap_mass: u32 = 0;
    for d in frame.drifts.iter().filter(|d| d.owner == WindowId(3)) {
        let heights = frame.drift_heights(d).expect("valid contour");
        for (offset, &h) in heights.iter().enumerate() {
            let x = d.x0 + offset as i32;
            if (130..160).contains(&x) {
                assert!(h <= 4, "drift at x={x} exceeded cap=4: h={h}");
                low_cap_mass += u32::from(h);
            }
            // Occluded gap [160, 175) and isolated right span [175, 200) must stay completely empty.
            assert!(
                x < 160,
                "snow leaked into occluded gap or across to [175, 200): x={x}, h={h}"
            );
        }
    }
    assert!(
        low_cap_mass > 0,
        "snow should relax seamlessly across cap=18..cap=4 boundary"
    );
}

#[test]
fn non_finite_dt_and_reversed_flake_limits_do_not_poison_or_panic() {
    let mut sim = Simulation::with_config(
        5,
        SimConfig {
            min_flakes: 300,
            max_flakes: 100,
            ..SimConfig::default()
        },
    );
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![],
        cursor: None,
    });
    assert!(sim.frame().flakes.len() <= 300);

    let before = sim.rng_state();
    sim.step(f32::NAN);
    sim.step(f32::INFINITY);
    sim.step(-0.5);
    assert_eq!(sim.rng_state(), before);

    sim.spawn_ambient_flake(Flake::basic(f32::NAN, 10.0, 2.0, 0, 200), 0.0, 50.0);
    assert!(
        sim.frame()
            .flakes
            .iter()
            .all(|f| f.x.is_finite() && f.y.is_finite() && f.radius.is_finite())
    );

    let mut nan_density = Simulation::with_config(
        6,
        SimConfig {
            flakes_per_megapixel: f32::NAN,
            ..SimConfig::default()
        },
    );
    nan_density.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![],
        cursor: None,
    });
    assert!(nan_density.frame().flakes.is_empty());
}

#[test]
fn jitter_round_trip_preserves_columns_and_duplicate_snapshots_still_detach() {
    let mut sim = Simulation::with_config(29, static_sim_config());
    let id = WindowId(88);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(100, 100, 200, 300),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim.spawn_ambient_flake(test_flake(150.0, 95.0), 0.0, 120.0);
    sim.step(0.1);
    let drifts_before = sim.frame().drifts.to_vec();
    assert!(!drifts_before.is_empty());

    // Jitter +1px in X, repeat a duplicate snapshot at 101, then return to 100.
    for rect in [
        Rect::new(101, 100, 201, 300),
        Rect::new(101, 100, 201, 300),
        Rect::new(100, 100, 200, 300),
    ] {
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect,
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.frame().drifts, drifts_before.as_slice());
        assert_eq!(sim.detached_count(), 0);
    }

    // Duplicate snapshots at 101 must NOT re-anchor: next 1px step to 102 still detaches!
    for rect in [Rect::new(101, 100, 201, 300), Rect::new(101, 100, 201, 300)] {
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect,
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
        assert_eq!(sim.frame().drifts, drifts_before.as_slice());
    }
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(102, 100, 202, 300),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(id), 0);
    assert!(sim.detached_count() > 0);
}

#[test]
fn paused_bottom_resize_preserves_visible_snow_without_detaching() {
    let mut sim = Simulation::with_config(31, static_sim_config());
    let id = WindowId(77);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(100, 120, 240, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim.spawn_ambient_flake(test_flake(170.0, 115.0), 0.0, 120.0);
    sim.step(0.1);
    let mass_before = sim.owner_drift_mass(id);
    assert!(mass_before > 0);

    sim.set_paused(true);
    // Bottom-edge-only resize while paused preserves accumulated top-edge snow cleanly.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(100, 120, 240, 500),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(id), mass_before);
    assert_eq!(sim.detached_count(), 0);

    // Top/left move while paused still purges without spawning detached snow.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(120, 140, 260, 520),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(id), 0);
    assert_eq!(sim.detached_count(), 0);
}

#[test]
fn large_monitor_area_sum_does_not_overflow_in_debug() {
    let mut sim = Simulation::new(44);
    let huge = Rect::new(0, 0, i32::MAX, i32::MAX);
    sim.apply_scene(Scene {
        monitors: vec![huge; 5],
        surfaces: vec![],
        cursor: None,
    });
    assert_eq!(sim.frame().flakes.len(), SimConfig::default().max_flakes);
    sim.step(1.0 / 60.0);
}

#[test]
fn edge_snow_survives_left_and_right_one_pixel_jitter_round_trips() {
    let mut sim = Simulation::with_config(37, static_sim_config());
    let id = WindowId(91);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(100, 120, 200, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });

    // Hit directly onto the extreme left (x=100) and right (x=199) edge columns.
    sim.spawn_ambient_flake(test_flake(100.0, 115.0), 0.0, 120.0);
    sim.spawn_ambient_flake(test_flake(199.0, 115.0), 0.0, 120.0);
    sim.step(0.1);
    let mass_before = sim.owner_drift_mass(id);
    let drifts_before = sim.frame().drifts.to_vec();
    assert!(mass_before > 0);

    // Right-then-back 1px jitter preserves left edge column completely.
    for rect in [Rect::new(101, 120, 201, 320), Rect::new(100, 120, 200, 320)] {
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect,
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
    }
    assert_eq!(sim.owner_drift_mass(id), mass_before);
    assert_eq!(sim.frame().drifts, drifts_before.as_slice());

    // Left-then-back 1px jitter preserves right edge column completely.
    for rect in [Rect::new(99, 120, 199, 320), Rect::new(100, 120, 200, 320)] {
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface {
                id,
                rect,
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            }],
            cursor: None,
        });
    }
    assert_eq!(sim.owner_drift_mass(id), mass_before);
    assert_eq!(sim.frame().drifts, drifts_before.as_slice());
}

#[test]
fn wide_monitor_area_samples_all_six_huge_monitors() {
    let mut sim = Simulation::new(45);
    let m_pos = Rect::new(0, 0, i32::MAX, i32::MAX);
    let m_neg = Rect::new(-i32::MAX, 0, 0, i32::MAX);
    sim.apply_scene(Scene {
        monitors: vec![m_pos, m_pos, m_pos, m_pos, m_pos, m_neg],
        surfaces: vec![],
        cursor: None,
    });
    assert_eq!(sim.frame().flakes.len(), SimConfig::default().max_flakes);
    let on_sixth = sim.frame().flakes.iter().filter(|f| f.x < 0.0).count();
    // Sixth monitor owns 1/6 of total >u64::MAX scene area (~75 of 450 expected).
    assert!(
        on_sixth > 20,
        "expected fair area-weighted sampling on 6th huge monitor, got {on_sixth}/450"
    );
}

#[test]
fn jitter_stash_survives_bottom_resize_restores_on_growth_and_prunes_on_shrink() {
    let mut sim = Simulation::with_config(41, static_sim_config());
    let id = WindowId(92);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(100, 120, 200, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim.spawn_ambient_flake(test_flake(199.0, 115.0), 0.0, 120.0);
    sim.step(0.1);
    let mass_before = sim.owner_drift_mass(id);
    let drifts_before = sim.frame().drifts.to_vec();
    assert!(mass_before > 0);

    // 1) Stash rightmost column by jittering left [100, 200) -> [99, 199), then resize bottom while running & paused.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(99, 120, 199, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(99, 120, 199, 360),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim.set_paused(true);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(99, 120, 199, 420),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim.set_paused(false);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(100, 120, 200, 420),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(id), mass_before);
    assert_eq!(sim.frame().drifts, drifts_before.as_slice());

    // 2) Right-edge growth while jittered brings stashed column back into visible bounds immediately.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(99, 120, 199, 420),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert!(sim.owner_drift_mass(id) < mass_before);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(99, 120, 205, 420),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(id), mass_before);
    assert_eq!(sim.frame().drifts, drifts_before.as_slice());

    // 3) Actual right-edge shrink past the stashed column prunes it so subsequent regrowth stays trimmed.
    let mut sim_shrink = Simulation::with_config(41, static_sim_config());
    sim_shrink.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(100, 120, 200, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim_shrink.spawn_ambient_flake(test_flake(199.0, 115.0), 0.0, 120.0);
    sim_shrink.step(0.1);
    let mass_shrink_init = sim_shrink.owner_drift_mass(id);
    assert!(mass_shrink_init > 0);
    sim_shrink.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(99, 120, 199, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim_shrink.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(99, 120, 199, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim_shrink.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(99, 120, 180, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim_shrink.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(99, 120, 205, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim_shrink.owner_drift_mass(id), 0);
}

#[test]
fn stashed_edge_snow_detaches_on_drag_shrink_and_combined_jitter_shrink() {
    let mut sim = Simulation::with_config(47, static_sim_config());
    let id = WindowId(95);
    let occluder_id = WindowId(96);

    // 1) Drag after jitter: settle ONLY on left edge x=100 (occluding [101, 200)), stash x=100 via +1px jitter,
    //    then drag +1px more to x=102 -> stashed x=100 must detach at x=100!
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![
            WindowSurface {
                id: occluder_id,
                rect: Rect::new(101, 80, 200, 200),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: false,
            },
            WindowSurface {
                id,
                rect: Rect::new(100, 120, 200, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            },
        ],
        cursor: None,
    });
    sim.spawn_ambient_flake(test_flake(100.0, 115.0), 0.0, 120.0);
    sim.step(0.1);
    assert!(sim.owner_drift_mass(id) > 0);

    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![
            WindowSurface {
                id: occluder_id,
                rect: Rect::new(102, 80, 201, 200),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: false,
            },
            WindowSurface {
                id,
                rect: Rect::new(101, 120, 201, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            },
        ],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(id), 0);
    assert_eq!(sim.detached_count(), 0);

    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(102, 120, 202, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim.detached_count(), 1);
    assert!((sim.frame().flakes[0].x - 100.0).abs() < 0.01);

    // 2) Running shrink after jitter: settle ONLY on right edge x=199, jitter left [99, 199) to stash x=199,
    //    then shrink right edge [99, 180) -> stashed x=199 must detach!
    let mut sim_shrink = Simulation::with_config(48, static_sim_config());
    sim_shrink.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![
            WindowSurface {
                id: occluder_id,
                rect: Rect::new(100, 80, 199, 200),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: false,
            },
            WindowSurface {
                id,
                rect: Rect::new(100, 120, 200, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            },
        ],
        cursor: None,
    });
    sim_shrink.spawn_ambient_flake(test_flake(199.0, 115.0), 0.0, 120.0);
    sim_shrink.step(0.1);
    assert!(sim_shrink.owner_drift_mass(id) > 0);

    sim_shrink.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![
            WindowSurface {
                id: occluder_id,
                rect: Rect::new(99, 80, 198, 200),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: false,
            },
            WindowSurface {
                id,
                rect: Rect::new(99, 120, 199, 320),
                kind: wf_core::SurfaceKind::AppWindow,
                settle_edge: wf_core::Edge::Top,
                can_settle: true,
            },
        ],
        cursor: None,
    });
    assert_eq!(sim_shrink.owner_drift_mass(id), 0);
    assert_eq!(sim_shrink.detached_count(), 0);

    sim_shrink.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(99, 120, 180, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert_eq!(sim_shrink.detached_count(), 1);
    assert!((sim_shrink.frame().flakes[0].x - 199.0).abs() < 0.01);

    // 3) Simultaneous 1px jitter + right-edge shrink: [100, 200) -> [99, 180) in one snapshot
    //    must detach columns >= 180 (both x=180 and x=195) and never resurrect on regrowth.
    let mut sim_combo = Simulation::with_config(49, static_sim_config());
    sim_combo.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(100, 120, 200, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    sim_combo.spawn_ambient_flake(test_flake(180.0, 115.0), 0.0, 120.0);
    sim_combo.spawn_ambient_flake(test_flake(195.0, 115.0), 0.0, 120.0);
    sim_combo.step(0.1);
    assert!(sim_combo.owner_drift_mass(id) > 0);

    sim_combo.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(99, 120, 180, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert!(sim_combo.detached_count() >= 2);
    assert!(
        sim_combo
            .frame()
            .flakes
            .iter()
            .any(|f| (f.x - 180.0).abs() < 0.01)
    );
    assert!(
        sim_combo
            .frame()
            .flakes
            .iter()
            .any(|f| (f.x - 195.0).abs() < 0.01)
    );

    sim_combo.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface {
            id,
            rect: Rect::new(99, 120, 205, 320),
            kind: wf_core::SurfaceKind::AppWindow,
            settle_edge: wf_core::Edge::Top,
            can_settle: true,
        }],
        cursor: None,
    });
    assert!(
        sim_combo
            .frame()
            .drifts
            .iter()
            .all(|d| d.owner != id || d.x1() <= 180),
        "shrunk columns >= 180 must not resurrect on regrowth: {:?}",
        sim_combo.frame().drifts
    );
}

#[test]
fn command_clear_snow_and_presets_update_simulation_state() {
    let mut sim = Simulation::new(101);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(
            WindowId(1),
            Rect::new(200, 200, 600, 500),
            true,
        )],
        cursor: None,
    });
    for _ in 0..300 {
        sim.step(1.0 / 60.0);
    }
    assert!(sim.owner_drift_mass(WindowId(1)) > 0);

    let before_blizzard = sim.frame().flakes.len();
    sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::Blizzard));
    let after_blizzard = sim.frame().flakes.len();
    assert!(after_blizzard >= before_blizzard);

    sim.apply_command(Command::ClearSnow);
    assert_eq!(sim.owner_drift_mass(WindowId(1)), 0);
    assert_eq!(sim.icicle_count(), 0);
    assert_eq!(sim.clump_count(), 0);
}

#[test]
fn closing_upper_window_cascades_snow_onto_lower_window() {
    let mut sim = Simulation::with_config(202, static_sim_config());
    let upper = WindowSurface::app(WindowId(1), Rect::new(200, 120, 400, 220), true);
    let lower = WindowSurface::app(WindowId(2), Rect::new(150, 260, 450, 500), true);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![upper, lower],
        cursor: None,
    });

    for _ in 0..10 {
        sim.spawn_ambient_flake(test_flake(300.0, 115.0), 0.0, 120.0);
    }
    sim.step(0.1);
    assert!(sim.owner_drift_mass(WindowId(1)) > 0);
    let lower_before = sim.owner_drift_mass(WindowId(2));

    // Close upper window -> spawns cascade clumps that fall onto lower window.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![lower],
        cursor: None,
    });
    assert!(sim.clump_count() > 0);

    for _ in 0..90 {
        sim.step(1.0 / 60.0);
    }
    assert!(
        sim.owner_drift_mass(WindowId(2)) > lower_before,
        "expected cascade from closed upper window to land on lower window"
    );
}

#[test]
fn cursor_sweep_brushes_window_drift_and_emits_spray() {
    let mut sim = Simulation::with_config(303, static_sim_config());
    let win = WindowSurface::app(WindowId(1), Rect::new(200, 200, 400, 400), true);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![win],
        cursor: None,
    });
    for _ in 0..8 {
        sim.spawn_ambient_flake(test_flake(300.0, 195.0), 0.0, 120.0);
    }
    sim.step(0.1);
    let mass_before = sim.owner_drift_mass(WindowId(1));
    assert!(mass_before > 0);

    sim.apply_cursor(
        Some(CursorSample {
            x: 260,
            y: 196,
            active: true,
        }),
        1.0 / 60.0,
    );
    sim.apply_cursor(
        Some(CursorSample {
            x: 340,
            y: 196,
            active: true,
        }),
        1.0 / 60.0,
    );

    assert!(sim.owner_drift_mass(WindowId(1)) < mass_before);
    assert!(sim.detached_count() > 0);
}

#[test]
fn stationary_window_grows_icicles_and_move_snaps_to_shards() {
    let mut sim = Simulation::new(404);
    let win = WindowSurface::app(WindowId(1), Rect::new(200, 160, 600, 360), true);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![win],
        cursor: None,
    });
    for _ in 0..360 {
        sim.step(1.0 / 60.0);
    }
    assert!(sim.icicle_count() > 0);

    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(
            WindowId(1),
            Rect::new(240, 190, 640, 390),
            true,
        )],
        cursor: None,
    });
    assert_eq!(sim.icicle_count(), 0);
    assert!(!sim.frame().shards.is_empty());
}

#[test]
fn runtime_density_scale_throttles_and_restores_ambient_flakes_without_mutating_intensity() {
    let mut sim = Simulation::new(505);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![],
        cursor: None,
    });

    let baseline_intensity = sim.config().intensity;
    let baseline_flakes = sim.ambient_flake_count();
    assert!(baseline_flakes > 0);
    assert_eq!(sim.frame().flakes.len(), baseline_flakes);

    // Non-finite values are ignored cleanly.
    sim.set_runtime_density_scale(f32::NAN);
    sim.set_runtime_density_scale(f32::INFINITY);
    assert_eq!(sim.ambient_flake_count(), baseline_flakes);

    // 0.75 scale trims ambient flakes proportionally without altering config intensity.
    sim.set_runtime_density_scale(0.75);
    let scaled_75 = sim.ambient_flake_count();
    assert!(scaled_75 < baseline_flakes);
    assert_eq!(
        scaled_75,
        ((baseline_flakes as f64) * 0.75).round() as usize
    );
    assert_eq!(sim.frame().flakes.len(), scaled_75);
    assert!((sim.config().intensity - baseline_intensity).abs() <= f32::EPSILON);

    // 0.50 scale trims further.
    sim.set_runtime_density_scale(0.50);
    let scaled_50 = sim.ambient_flake_count();
    assert!(scaled_50 < scaled_75);
    assert_eq!(
        scaled_50,
        ((baseline_flakes as f64) * 0.50).round() as usize
    );
    assert_eq!(sim.frame().flakes.len(), scaled_50);
    assert!((sim.config().intensity - baseline_intensity).abs() <= f32::EPSILON);

    // 0.0 scale reduces target to zero; negative values clamp to 0.0.
    sim.set_runtime_density_scale(-0.5);
    assert_eq!(sim.ambient_flake_count(), 0);
    assert_eq!(sim.frame().flakes.len(), 0);
    assert!((sim.config().intensity - baseline_intensity).abs() <= f32::EPSILON);

    // Restoring to 1.0 (or >1.0 clamped) restores baseline flake count.
    sim.set_runtime_density_scale(1.5);
    assert_eq!(sim.ambient_flake_count(), baseline_flakes);
    assert_eq!(sim.frame().flakes.len(), baseline_flakes);
    assert!((sim.config().intensity - baseline_intensity).abs() <= f32::EPSILON);

    // Paused scale changes take effect on resume without touching paused RNG.
    sim.set_paused(true);
    let rng_paused = sim.rng_state();
    sim.set_runtime_density_scale(0.50);
    assert_eq!(sim.rng_state(), rng_paused);
    assert_eq!(sim.ambient_flake_count(), baseline_flakes);
    sim.set_paused(false);
    sim.step(1.0 / 60.0);
    assert_eq!(sim.ambient_flake_count(), scaled_50);
}

#[test]
fn display_scale_updates_ui_scale_max_drift_height_and_ambient_flake_radii() {
    let mut sim = Simulation::new(601);
    let win = WindowSurface::app(WindowId(1), Rect::new(100, 120, 500, 420), true);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![win],
        cursor: None,
    });

    assert_eq!(sim.display_scale(), 1.0);
    assert_eq!(sim.frame().ui_scale, 1.0);
    let avg_radius_1x: f32 = sim.frame().flakes.iter().map(|f| f.radius).sum::<f32>()
        / sim.frame().flakes.len().max(1) as f32;

    // Non-finite values are ignored; out-of-range finite values clamp to 0.75..=2.5.
    sim.set_display_scale(f32::NAN);
    sim.set_display_scale(f32::INFINITY);
    assert_eq!(sim.display_scale(), 1.0);

    sim.set_display_scale(0.2);
    assert_eq!(sim.display_scale(), 0.75);
    assert_eq!(sim.frame().ui_scale, 0.75);

    sim.set_display_scale(2.0);
    assert_eq!(sim.display_scale(), 2.0);
    assert_eq!(sim.frame().ui_scale, 2.0);

    let expected_cap = (f32::from(DEFAULT_MAX_DRIFT_HEIGHT) * sim.config().snow_depth * 2.0)
        .round()
        .clamp(6.0, 44.0) as u8;
    assert_eq!(sim.exposed_ledges()[0].max_height, expected_cap);

    let avg_radius_2x: f32 = sim.frame().flakes.iter().map(|f| f.radius).sum::<f32>()
        / sim.frame().flakes.len().max(1) as f32;
    assert!(
        avg_radius_2x > avg_radius_1x * 1.3,
        "expected larger flake radii at 2x scale: 1x={avg_radius_1x}, 2x={avg_radius_2x}"
    );

    // Theme, flake size, snow depth, melt speed, and frost vignette commands update live state.
    sim.apply_command(Command::SetTheme(wf_core::WinterTheme::ArcticAurora));
    sim.apply_command(Command::SetFrostVignette(0.72));
    sim.apply_command(Command::SetSnowDepth(0.5));
    sim.apply_command(Command::SetMeltSpeed(1.2));
    sim.apply_command(Command::SetFlakeSize(1.5));
    let frame = sim.frame();
    assert_eq!(frame.theme, wf_core::WinterTheme::ArcticAurora);
    assert!((frame.frost_vignette - 0.72).abs() < 1e-4);
    let depth_cap = (f32::from(DEFAULT_MAX_DRIFT_HEIGHT) * 0.5 * 2.0)
        .round()
        .clamp(6.0, 44.0) as u8;
    assert_eq!(sim.exposed_ledges()[0].max_height, depth_cap);
}

#[test]
fn gentle_drag_inertia_retains_majority_mass_while_vigorous_shake_sheds_clumps() {
    let mut sim = Simulation::new(602);
    let id = WindowId(12);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(id, Rect::new(200, 200, 600, 500), true)],
        cursor: None,
    });

    // Build deep, visible drift on the window using direct test flakes with auto_spawn enabled.
    for x in (240..560).step_by(4) {
        for _ in 0..3 {
            sim.spawn_ambient_flake(test_flake(x as f32, 195.0), 0.0, 120.0);
        }
    }
    sim.step(0.1);
    let mass_before = sim.owner_drift_mass(id);
    assert!(mass_before > 100);
    let detached_before = sim.detached_count();

    // Gentle drag <= 12px retains ~85% of mass and spawns trailing detached flakes.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(id, Rect::new(208, 202, 608, 502), true)],
        cursor: None,
    });
    let mass_after_gentle = sim.owner_drift_mass(id);
    assert!(
        mass_after_gentle > (mass_before * 70) / 100 && mass_after_gentle < mass_before,
        "expected ~85% mass retained after gentle drag: before={mass_before}, after={mass_after_gentle}"
    );
    assert!(sim.detached_count() > detached_before);

    // Vigorous back-and-forth shake triggers VigorousShake and sheds cascade clumps.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(id, Rect::new(310, 202, 710, 502), true)],
        cursor: None,
    });
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(id, Rect::new(190, 202, 590, 502), true)],
        cursor: None,
    });
    assert_eq!(sim.owner_drift_mass(id), 0);
    assert!(sim.detached_count() > 0);

    // Fresh drift subjected to a direct vigorous reversal sheds cascade clumps.
    let mut shake_sim = Simulation::new(603);
    let shake_id = WindowId(13);
    shake_sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(
            shake_id,
            Rect::new(200, 200, 600, 500),
            true,
        )],
        cursor: None,
    });
    for x in (240..560).step_by(4) {
        for _ in 0..3 {
            shake_sim.spawn_ambient_flake(test_flake(x as f32, 195.0), 0.0, 120.0);
        }
    }
    shake_sim.step(0.1);
    // Prime velocity rightward, then slam leftward across >12px so MotionTracker classifies VigorousShake.
    shake_sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(
            shake_id,
            Rect::new(320, 200, 720, 500),
            true,
        )],
        cursor: None,
    });
    // Refill on new location, wait one stationary step? No: test rapid reversal while pile is intact.
    let mut sim_rev = Simulation::new(604);
    let rev_id = WindowId(14);
    sim_rev.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(
            rev_id,
            Rect::new(200, 200, 600, 500),
            true,
        )],
        cursor: None,
    });
    // 1px jitter doesn't shed; rapid 10px right then 120px left reverses velocity while retaining snow on first gentle step.
    for x in (240..560).step_by(4) {
        for _ in 0..3 {
            sim_rev.spawn_ambient_flake(test_flake(x as f32, 195.0), 0.0, 120.0);
        }
    }
    sim_rev.step(0.1);
    sim_rev.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(
            rev_id,
            Rect::new(210, 200, 610, 500),
            true,
        )],
        cursor: None,
    });
    assert!(sim_rev.owner_drift_mass(rev_id) > 0);
    sim_rev.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(
            rev_id,
            Rect::new(100, 200, 500, 500),
            true,
        )],
        cursor: None,
    });
    assert!(sim_rev.clump_count() > 0);
    assert_eq!(sim_rev.owner_drift_mass(rev_id), 0);
}

#[test]
fn interactive_toy_and_shake_commands_mutate_frame_primitives_immediately() {
    let mut sim = Simulation::new(605);
    let win = WindowSurface::app(WindowId(1), Rect::new(200, 180, 650, 460), true);
    let taskbar = WindowSurface::taskbar(
        WindowId(2),
        Rect::new(0, 1030, 1920, 1080),
        wf_core::Edge::Top,
        true,
    );
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![win, taskbar],
        cursor: None,
    });

    assert!(sim.frame().snowplows.is_empty());
    assert!(sim.frame().snowmen.is_empty());

    sim.apply_command(Command::TriggerSnowplow);
    assert_eq!(sim.frame().snowplows.len(), 1);

    sim.apply_command(Command::TriggerSnowman);
    assert_eq!(sim.frame().snowmen.len(), 1);

    // Build drift and icicles, then shake all loose immediately.
    for x in (240..600).step_by(5) {
        for _ in 0..3 {
            sim.spawn_ambient_flake(test_flake(x as f32, 175.0), 0.0, 120.0);
        }
    }
    for _ in 0..180 {
        sim.step(1.0 / 60.0);
    }
    assert!(sim.owner_drift_mass(WindowId(1)) > 0);
    assert!(sim.icicle_count() > 0);

    sim.apply_command(Command::ShakeAllSnow);
    assert!(sim.clump_count() > 0);
    assert_eq!(sim.icicle_count(), 0);
    assert!(!sim.frame().shards.is_empty());
}

#[test]
fn clustered_icicles_vary_spacing_and_snap_all_icicles_converts_to_shards() {
    let scene = Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(
            WindowId(1),
            Rect::new(100, 120, 900, 360),
            true,
        )],
        cursor: None,
    };
    let mut engine = icicles::IcicleEngine::new();
    let mut rng = rng::SplitMix64::new(777);
    engine.apply_scene(&scene, true, false);
    for _ in 0..240 {
        engine.step(1.0 / 30.0, &scene.monitors, true, true, &mut rng);
    }

    let mut icicles_out = Vec::new();
    let mut shards_out = Vec::new();
    engine.fill_frame(&mut icicles_out, &mut shards_out);
    assert!(icicles_out.len() >= 4);

    // Verify organic varied spacing (not all uniform intervals) and valid root widths/lengths.
    icicles_out.sort_by(|a, b| a.x.total_cmp(&b.x));
    let gaps: Vec<f32> = icicles_out.windows(2).map(|w| w[1].x - w[0].x).collect();
    let min_gap = gaps.iter().copied().fold(f32::MAX, f32::min);
    let max_gap = gaps.iter().copied().fold(0.0_f32, f32::max);
    assert!(min_gap >= 10.0 - 1e-3, "min gap too tight: {min_gap}");
    assert!(
        max_gap - min_gap > 5.0,
        "expected varied organic gaps, got min={min_gap}, max={max_gap}"
    );
    assert!(icicles_out.iter().all(|ic| ic.root_width <= 8.6));

    // Paused snap_all_icicles is a no-op; unpaused converts all attached slots into shards.
    let count_before = engine.icicle_count();
    engine.set_paused(true);
    engine.snap_all_icicles();
    assert_eq!(engine.icicle_count(), count_before);
    assert_eq!(engine.shard_count(), 0);

    engine.set_paused(false);
    engine.snap_all_icicles();
    assert_eq!(engine.icicle_count(), 0);
    assert_eq!(engine.shard_count(), count_before);
}

#[test]
fn gentle_drag_30_diagonal_moves_retains_at_least_40_percent_and_trails_flakes() {
    let mut sim = Simulation::new(606);
    assert!(sim.config().snow_depth > 1.0);
    let id = WindowId(15);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(id, Rect::new(200, 200, 600, 500), true)],
        cursor: None,
    });

    for x in (230..570).step_by(4) {
        for _ in 0..4 {
            sim.spawn_ambient_flake(test_flake(x as f32, 195.0), 0.0, 120.0);
        }
    }
    sim.step(0.1);
    let initial_mass = sim.owner_drift_mass(id);
    assert!(initial_mass > 200);
    assert_eq!(sim.detached_count(), 0);

    for step in 1..=30 {
        let left = 200 + step * 2;
        let top = 200 + step;
        sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(
                id,
                Rect::new(left, top, left + 400, top + 300),
                true,
            )],
            cursor: None,
        });
    }

    let final_mass = sim.owner_drift_mass(id);
    assert!(
        final_mass * 100 >= initial_mass * 40,
        "expected at least 40% mass retained after 30 gentle diagonal moves: initial={initial_mass}, final={final_mass}"
    );
    assert!(
        sim.detached_count() > 0,
        "expected trailing detached flakes to be emitted across gentle drags"
    );
}

#[test]
fn live_snow_pillow_deposits_wider_puff_than_static_and_accumulates_under_gentle_melt() {
    let mut static_sim = Simulation::with_config(701, static_sim_config());
    let mut live_sim = Simulation::new(702);
    live_sim.set_runtime_density_scale(0.0);
    let win = WindowSurface::app(WindowId(1), Rect::new(200, 200, 500, 450), true);
    let scene = Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![win],
        cursor: None,
    };
    static_sim.apply_scene(scene.clone());
    live_sim.apply_scene(scene);

    static_sim.spawn_ambient_flake(test_flake(350.0, 195.0), 0.0, 120.0);
    live_sim.spawn_ambient_flake(test_flake(350.0, 195.0), 0.0, 120.0);
    static_sim.step(0.1);
    live_sim.step(0.1);

    // Static mode keeps the exact 5-column spread; live auto_spawn mode deposits the 23-column dome pillow.
    assert_eq!(static_sim.owner_drift_mass(WindowId(1)), 9);
    assert_eq!(live_sim.owner_drift_mass(WindowId(1)), 39);
    let static_cols = static_sim.owners[&WindowId(1)]
        .cells
        .iter()
        .filter(|&&h| h > 0)
        .count();
    let live_cols = live_sim.owners[&WindowId(1)]
        .cells
        .iter()
        .filter(|&&h| h > 0)
        .count();
    assert_eq!(static_cols, 5);
    assert!(
        live_cols >= 15,
        "expected relaxed pillow width >= 15, got {live_cols}"
    );

    // With default melt_speed (0.12), both GentleSnow and WinterStorm accumulate steady drifts.
    for preset in [
        wf_core::WeatherPreset::GentleSnow,
        wf_core::WeatherPreset::WinterStorm,
    ] {
        let mut weather_sim = Simulation::new(703);
        let mut cfg = AppConfig::default();
        cfg.apply_command(Command::SetPreset(preset));
        weather_sim.apply_config(cfg);
        weather_sim.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(
                WindowId(1),
                Rect::new(200, 240, 800, 640),
                true,
            )],
            cursor: None,
        });
        for _ in 0..300 {
            weather_sim.step(1.0 / 30.0);
        }
        let mass_10s = weather_sim.owner_drift_mass(WindowId(1));
        for _ in 0..300 {
            weather_sim.step(1.0 / 30.0);
        }
        let mass_20s = weather_sim.owner_drift_mass(WindowId(1));
        assert!(
            mass_10s > 500 && mass_20s > mass_10s,
            "expected steady growth under {preset:?} with default melt: 10s={mass_10s}, 20s={mass_20s}"
        );
    }
}

#[test]
fn gentle_drag_40_moves_translates_snow_and_icicles_caps_shed_and_snaps_on_shake() {
    let mut sim = Simulation::new(801);
    sim.set_runtime_density_scale(0.0);
    let id = WindowId(81);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(id, Rect::new(200, 200, 600, 480), true)],
        cursor: None,
    });

    // Grow icicles first, then deposit a localized snowbank in owner-local [140..280] (screen [340..480]).
    for _ in 0..180 {
        sim.step(1.0 / 30.0);
    }
    for x in (348..472).step_by(4) {
        for _ in 0..4 {
            sim.spawn_ambient_flake(test_flake(x as f32, 195.0), 0.0, 120.0);
        }
    }
    sim.step(0.1);

    let initial_mass = sim.owner_drift_mass(id);
    assert!(initial_mass > 300);
    let initial_icicles = sim.icicle_count();
    assert!(initial_icicles > 0);
    let initial_icicle_snapshot: Vec<Icicle> = sim.frame().icicles.to_vec();

    // Owner-local left margin [0..80] starts empty.
    assert!(
        sim.owners[&id].cells[0..80].iter().all(|&h| h == 0),
        "expected left edge margin to start empty"
    );

    for step in 1..=40 {
        let detached_before = sim.detached_count();
        let left = 200 + step * 2;
        let top = 200 + step;
        sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![WindowSurface::app(
                    id,
                    Rect::new(left, top, left + 400, top + 280),
                    true,
                )],
                cursor: None,
            },
            1.0 / 30.0,
        );
        let shed_delta = sim.detached_count().saturating_sub(detached_before);
        assert!(
            shed_delta <= MAX_GENTLE_SHED_COLS,
            "shed count {shed_delta} exceeded MAX_GENTLE_SHED_COLS on step {step}"
        );
    }

    // Snow translated in owner-local coordinates: left margin stays empty, interior carries snow.
    assert!(
        sim.owners[&id].cells[0..80].iter().all(|&h| h == 0),
        "snow shifted backward in owner-local coordinates instead of moving with window"
    );
    assert!(
        sim.owners[&id].cells[140..280].iter().any(|&h| h >= 3),
        "expected carried snowbank to remain in owner-local interior"
    );

    let final_mass = sim.owner_drift_mass(id);
    assert!(
        final_mass * 100 >= initial_mass * 85,
        "expected >= 85% mass retained across 40 gentle moves: initial={initial_mass}, final={final_mass}"
    );

    // Emitted powder-puff detached flakes use soft sprites 0 or 6 and larger radii.
    assert!(!sim.detached.is_empty());
    assert!(
        sim.detached
            .iter()
            .all(|f| (f.sprite == 0 || f.sprite == 6) && f.radius >= 2.2)
    );

    // Icicles remained attached and translated by total (80, 40) across all 40 gentle drags.
    assert_eq!(sim.icicle_count(), initial_icicles);
    assert!(sim.frame().shards.is_empty());
    for (before, after) in initial_icicle_snapshot
        .iter()
        .zip(sim.frame().icicles.iter())
    {
        assert!((after.x - (before.x + 80.0)).abs() < 1e-3);
        assert_eq!(after.root_y, before.root_y + 40);
    }

    // Vigorous shake snaps icicles into shards and sheds the snowbank.
    sim.apply_scene_with_dt(
        Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(id, Rect::new(420, 240, 820, 520), true)],
            cursor: None,
        },
        1.0 / 60.0,
    );
    sim.apply_scene_with_dt(
        Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(id, Rect::new(220, 240, 620, 520), true)],
            cursor: None,
        },
        1.0 / 60.0,
    );
    assert_eq!(sim.icicle_count(), 0);
    assert!(!sim.frame().shards.is_empty());
    assert_eq!(sim.owner_drift_mass(id), 0);
}

#[test]
fn apply_scene_with_dt_scales_window_velocity_and_clamps_invalid_dt() {
    let id = WindowId(82);
    let start_rect = Rect::new(200, 200, 500, 450);
    let moved_rect = Rect::new(210, 204, 510, 454);

    let mut fast_sim = Simulation::new(802);
    let mut slow_sim = Simulation::new(802);
    fast_sim.apply_scene_with_dt(
        Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(id, start_rect, true)],
            cursor: None,
        },
        0.01,
    );
    slow_sim.apply_scene_with_dt(
        Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(id, start_rect, true)],
            cursor: None,
        },
        0.10,
    );

    fast_sim.apply_scene_with_dt(
        Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(id, moved_rect, true)],
            cursor: None,
        },
        0.01,
    );
    slow_sim.apply_scene_with_dt(
        Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(id, moved_rect, true)],
            cursor: None,
        },
        0.10,
    );

    let fast_motion = fast_sim.motion_tracker.motion(id).expect("fast motion");
    let slow_motion = slow_sim.motion_tracker.motion(id).expect("slow motion");
    assert!(fast_motion.vx.is_finite() && fast_motion.vy.is_finite());
    assert!(slow_motion.vx.is_finite() && slow_motion.vy.is_finite());
    assert!(fast_motion.vx > slow_motion.vx * 1.5);
    assert!(fast_motion.vy > slow_motion.vy * 1.5);

    // Non-finite or non-positive dt falls back cleanly without NaN poisoning.
    fast_sim.apply_scene_with_dt(
        Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(id, Rect::new(214, 206, 514, 456), true)],
            cursor: None,
        },
        f32::NAN,
    );
    let fallback_motion = fast_sim.motion_tracker.motion(id).expect("fallback motion");
    assert!(fallback_motion.vx.is_finite() && fallback_motion.vy.is_finite());
}

#[test]
fn live_pillow_deposition_and_relaxation_avoids_45_deg_slopes_and_spike_tips() {
    let mut sim = Simulation::new(803);
    sim.set_runtime_density_scale(0.0);
    let id = WindowId(83);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(id, Rect::new(100, 200, 500, 500), true)],
        cursor: None,
    });

    // Drop a heavy cluster of flakes to build a tall snowbank mound.
    for offset in -6..=6 {
        for _ in 0..4 {
            sim.spawn_ambient_flake(test_flake((300 + offset) as f32, 195.0), 0.0, 120.0);
        }
    }
    for _ in 0..60 {
        sim.step(1.0 / 30.0);
    }

    let owner = &sim.owners[&id];
    let max_h = owner.cells.iter().copied().max().unwrap_or(0);
    assert!(max_h >= 8, "expected substantial mound, got max_h={max_h}");

    // Across the exposed interior run, verify gentle curvature (no 1px spike tips or 45-deg slopes).
    for idx in 1..(owner.cells.len() - 1) {
        let h = owner.cells[idx];
        if h >= 3 {
            assert!(
                !(h > owner.cells[idx - 1] && h > owner.cells[idx + 1]),
                "isolated 1px spike tip at idx={idx}: {:?}",
                &owner.cells[idx - 1..=idx + 1]
            );
        }
    }
    for idx in 0..(owner.cells.len() - 2) {
        let h0 = owner.cells[idx];
        let h2 = owner.cells[idx + 2];
        assert!(
            h0.abs_diff(h2) <= 1 || (h0 < 3 && h2 < 3),
            "steep 45-degree 2-step slope at idx={idx}: {:?}",
            &owner.cells[idx..=idx + 2]
        );
    }
}

#[test]
fn melt_speed_command_visibly_melts_icicles_in_simulation() {
    let mut slow_sim = Simulation::new(804);
    let mut fast_sim = Simulation::new(804);
    let scene = Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(
            WindowId(84),
            Rect::new(200, 150, 700, 400),
            true,
        )],
        cursor: None,
    };
    slow_sim.apply_scene(scene.clone());
    fast_sim.apply_scene(scene);

    for _ in 0..180 {
        slow_sim.step(1.0 / 30.0);
        fast_sim.step(1.0 / 30.0);
    }
    assert!(slow_sim.icicle_count() > 0);
    assert_eq!(slow_sim.icicle_count(), fast_sim.icicle_count());

    // Turn off snowfall and set high melt_speed on fast_sim while keeping icicles enabled.
    slow_sim.config.auto_spawn = false;
    fast_sim.config.auto_spawn = false;
    slow_sim.ambient.clear();
    fast_sim.ambient.clear();
    slow_sim.apply_command(Command::SetMeltSpeed(0.12));
    fast_sim.apply_command(Command::SetMeltSpeed(1.9));

    for _ in 0..180 {
        slow_sim.step(1.0 / 30.0);
        fast_sim.step(1.0 / 30.0);
    }

    let slow_total: f32 = slow_sim.frame().icicles.iter().map(|i| i.length).sum();
    let fast_total: f32 = fast_sim.frame().icicles.iter().map(|i| i.length).sum();
    assert!(
        fast_total < slow_total * 0.5,
        "expected SetMeltSpeed(1.9) to visibly melt icicles: slow={slow_total}, fast={fast_total}"
    );
}

#[test]
fn gentle_drag_is_rate_independent_across_30hz_and_10hz_while_teleports_detach() {
    let win_id = WindowId(90);
    let base_rect = Rect::new(120, 140, 620, 420);

    let setup_sim = || {
        let mut s = Simulation::new(901);
        s.set_runtime_density_scale(0.0);
        s.apply_scene(Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(win_id, base_rect, true)],
            cursor: None,
        });
        for x in (160..580).step_by(5) {
            for _ in 0..2 {
                s.spawn_ambient_flake(test_flake(x as f32, 134.0), 0.0, 120.0);
            }
        }
        for _ in 0..240 {
            s.step(1.0 / 60.0);
        }
        s
    };

    // Steady 400 px/s drag over 3.0s at 30 Hz (13.3 px/step) and 10 Hz (40 px/step).
    let mut sim_30hz = setup_sim();
    let mut sim_10hz = setup_sim();
    let init_30 = sim_30hz.owner_drift_mass(win_id);
    let init_10 = sim_10hz.owner_drift_mass(win_id);
    let icicles_30 = sim_30hz.icicle_count();
    let icicles_10 = sim_10hz.icicle_count();
    assert!(init_30 > 200 && icicles_30 > 0);
    assert_eq!(init_30, init_10);
    assert_eq!(icicles_30, icicles_10);

    for frame in 1..=180usize {
        let left = base_rect.left + ((frame as f32) * (400.0 / 60.0)).round() as i32;
        let top = base_rect.top + ((frame as f32) * (90.0 / 60.0)).round() as i32;
        let rect = Rect::new(
            left,
            top,
            left + base_rect.width(),
            top + base_rect.height(),
        );
        if frame % 2 == 0 {
            sim_30hz.apply_scene_with_dt(
                Scene {
                    monitors: vec![monitor_1080p()],
                    surfaces: vec![WindowSurface::app(win_id, rect, true)],
                    cursor: None,
                },
                2.0 / 60.0,
            );
        }
        if frame % 6 == 0 {
            sim_10hz.apply_scene_with_dt(
                Scene {
                    monitors: vec![monitor_1080p()],
                    surfaces: vec![WindowSurface::app(win_id, rect, true)],
                    cursor: None,
                },
                6.0 / 60.0,
            );
        }
        sim_30hz.step(1.0 / 60.0);
        sim_10hz.step(1.0 / 60.0);
    }

    let rem_30 = sim_30hz.owner_drift_mass(win_id);
    let rem_10 = sim_10hz.owner_drift_mass(win_id);
    assert!(
        rem_30 * 100 >= init_30 * 75,
        "30 Hz gentle drag should retain >= 75% mass: init={init_30}, rem={rem_30}"
    );
    assert!(
        rem_10 * 100 >= init_10 * 75,
        "10 Hz gentle drag should retain >= 75% mass: init={init_10}, rem={rem_10}"
    );
    assert!(sim_30hz.icicle_count() > 0 && sim_10hz.icicle_count() > 0);

    // A true >180px teleport still detaches snow and snaps icicles cleanly.
    sim_30hz.apply_scene_with_dt(
        Scene {
            monitors: vec![monitor_1080p()],
            surfaces: vec![WindowSurface::app(
                win_id,
                Rect::new(20, 20, 20 + base_rect.width(), 20 + base_rect.height()),
                true,
            )],
            cursor: None,
        },
        1.0 / 30.0,
    );
    assert_eq!(sim_30hz.owner_drift_mass(win_id), 0);
    assert_eq!(sim_30hz.icicle_count(), 0);
}

#[test]
fn vigorous_shake_sheds_progressively_keeping_remnant_and_shattering_icicles() {
    let front = WindowId(91);
    let back = WindowId(92);
    let mut sim = Simulation::new(902);
    sim.set_runtime_density_scale(0.0);

    let base_front = Rect::new(200, 120, 700, 380);
    let back_rect = Rect::new(100, 500, 900, 760);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![
            WindowSurface::app(front, base_front, true),
            WindowSurface::app(back, back_rect, true),
        ],
        cursor: None,
    });
    for x in (240..660).step_by(5) {
        for _ in 0..3 {
            sim.spawn_ambient_flake(test_flake(x as f32, 114.0), 0.0, 120.0);
        }
    }
    for _ in 0..360 {
        sim.step(1.0 / 30.0);
    }

    let initial_front_mass = sim.owner_drift_mass(front);
    let initial_icicles = sim.icicle_count();
    assert!(initial_front_mass > 300 && initial_icicles > 0);

    // Apply back-and-forth shake reversals and verify partial clump shedding with intact remnant.
    for &(offset_x, dt) in &[(40, 0.05), (-42, 0.05), (42, 0.05)] {
        let rect = Rect::new(
            base_front.left + offset_x,
            base_front.top,
            base_front.right + offset_x,
            base_front.bottom,
        );
        sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor_1080p()],
                surfaces: vec![
                    WindowSurface::app(front, rect, true),
                    WindowSurface::app(back, back_rect, true),
                ],
                cursor: None,
            },
            dt,
        );
        sim.step(dt);
    }

    let remnant_mass = sim.owner_drift_mass(front);
    assert!(
        remnant_mass > 0 && remnant_mass < initial_front_mass,
        "shake should shed mass while preserving an active remnant: init={initial_front_mass}, rem={remnant_mass}"
    );
    assert!(sim.clump_count() > 0);
    assert!(!sim.frame().shards.is_empty());

    // Let shed clumps settle onto the lower window and verify splash + lower-ledge mass gain.
    for _ in 0..90 {
        sim.step(1.0 / 30.0);
    }
    assert!(sim.owner_drift_mass(back) > 0);
}

#[test]
fn occlusion_cover_and_clump_landing_emit_powder_puffs() {
    let mut sim = Simulation::new(903);
    sim.set_runtime_density_scale(0.0);
    let back = WindowId(93);
    let front = WindowId(94);
    let back_rect = Rect::new(100, 220, 600, 500);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(back, back_rect, true)],
        cursor: None,
    });
    for x in (140..360).step_by(6) {
        for _ in 0..3 {
            sim.spawn_ambient_flake(test_flake(x as f32, 214.0), 0.0, 120.0);
        }
    }
    for _ in 0..40 {
        sim.step(1.0 / 30.0);
    }
    assert!(sim.owner_drift_mass(back) > 100);

    // Cover back's snowbank with a newly opened front window -> emits displaced puffs.
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![
            WindowSurface::app(front, Rect::new(100, 140, 420, 320), true),
            WindowSurface::app(back, back_rect, true),
        ],
        cursor: None,
    });
    assert!(
        !sim.detached.is_empty(),
        "covering an active snowbank should emit displaced powder puffs"
    );
}

#[test]
fn depth_aware_spawning_uses_soft_bokeh_for_near_and_crystals_for_mid() {
    let mut sim = Simulation::new(2026);
    let win = WindowId(1);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(win, Rect::new(100, 120, 600, 420), true)],
        cursor: None,
    });

    let frame = sim.frame();
    assert!(!frame.flakes.is_empty());

    let mut near_count = 0usize;
    let mut far_count = 0usize;
    let mut mid_crisp_crystals = 0usize;
    for flake in frame.flakes {
        match flake.depth {
            DepthLayer::Near => {
                near_count += 1;
                assert!(
                    [0, 5, 6].contains(&flake.sprite),
                    "expected soft bokeh/puff sprite for Near depth, got {}",
                    flake.sprite
                );
                assert!(
                    (172..=224).contains(&flake.alpha),
                    "expected translucent foreground bokeh alpha, got {}",
                    flake.alpha
                );
            }
            DepthLayer::Far => {
                far_count += 1;
                assert!(
                    [0, 3, 6].contains(&flake.sprite),
                    "expected delicate distant sprite for Far depth, got {}",
                    flake.sprite
                );
            }
            DepthLayer::Mid => {
                if [1, 2, 4, 7].contains(&flake.sprite) {
                    mid_crisp_crystals += 1;
                }
            }
        }
    }
    assert!(near_count > 0 && far_count > 0);
    assert!(
        mid_crisp_crystals > 0,
        "expected varied crisp crystals across Mid depth layer"
    );
}

#[test]
fn live_flakes_land_at_visible_drift_crest_height() {
    let mut sim = Simulation::new(777);
    sim.set_runtime_density_scale(0.0);
    let win = WindowId(55);
    sim.apply_scene(Scene {
        monitors: vec![monitor_1080p()],
        surfaces: vec![WindowSurface::app(win, Rect::new(100, 220, 500, 500), true)],
        cursor: None,
    });
    if let Some(owner) = sim.owners.get_mut(&win) {
        owner.cells.fill(14);
    }
    let initial_mass = sim.owner_drift_mass(win);
    assert_eq!(initial_mass, 400 * 14);

    // Spawn at y=204 moving +4 px in 1 step -> crosses visible crest (220 - 14 = 206) without reaching y=220.
    sim.spawn_ambient_flake(test_flake(250.0, 204.0), 0.0, 120.0);
    sim.step(1.0 / 30.0);

    assert!(
        sim.owner_drift_mass(win) > initial_mass,
        "expected live flake to settle on visible crest at y=206"
    );
    assert!(
        sim.frame().flakes.iter().all(|f| f.y < 0.0),
        "expected landed live flake to respawn above monitor top before reaching bare ledge y=220"
    );
}

#[test]
fn mixed_dpi_monitors_size_flakes_per_monitor_and_rescale_across_seam() {
    let mut sim = Simulation::new(404);
    let left = Rect::new(-1920, 0, 0, 1080);
    let right = Rect::new(0, 0, 3840, 2160);
    sim.apply_scene(Scene {
        monitors: vec![left, right],
        surfaces: vec![],
        cursor: None,
    });
    sim.set_monitor_scales(vec![(left, 1.0), (right, 2.0)]);

    let flakes = sim.frame().flakes;
    let left_radii: Vec<f32> = flakes
        .iter()
        .filter(|f| f.x < 0.0)
        .map(|f| f.radius)
        .collect();
    let right_radii: Vec<f32> = flakes
        .iter()
        .filter(|f| f.x >= 0.0)
        .map(|f| f.radius)
        .collect();
    assert!(!left_radii.is_empty() && !right_radii.is_empty());
    let left_avg = left_radii.iter().sum::<f32>() / left_radii.len() as f32;
    let right_avg = right_radii.iter().sum::<f32>() / right_radii.len() as f32;
    assert!(
        right_avg > left_avg * 1.6,
        "expected 200% monitor flakes to average >1.6x larger than 100% monitor: left={left_avg:.2}, right={right_avg:.2}"
    );

    // Track a specific ambient flake crossing the x=0 seam from 1.0 -> 2.0.
    sim.ambient.clear();
    sim.set_runtime_density_scale(0.0);
    sim.ambient.push(AmbientFlake {
        x: -2.0,
        y: 200.0,
        vx: 120.0,
        vy: 0.0,
        sway_phase: 0.0,
        sway_amp: 0.0,
        radius: 3.0,
        base_radius: Some(3.0),
        sprite: 0,
        alpha: 200,
        pass_through: true,
        depth: DepthLayer::Mid,
        rotation_rad: 0.0,
        rot_speed: 0.0,
        flutter_phase: 0.0,
    });
    sim.step(0.05);
    assert!(
        sim.ambient[0].x > 0.0,
        "flake should cross seam into 2.0 monitor"
    );
    assert!(
        sim.ambient[0].radius >= 5.5,
        "expected crossing flake to rescale cleanly to 2.0x (~6.0), got {}",
        sim.ambient[0].radius
    );
}

#[test]
fn bezel_overhang_clamps_against_foreground_windows_and_monitor_bottom() {
    let mut sim = Simulation::new(606);
    sim.set_monitor_bottom_fallback(true);
    let front = WindowId(1);
    let back = WindowId(2);
    sim.apply_scene(Scene {
        monitors: vec![Rect::new(0, 0, 1920, 1080)],
        surfaces: vec![
            WindowSurface::app(front, Rect::new(260, 202, 520, 480), true),
            WindowSurface::app(back, Rect::new(100, 200, 600, 500), true),
        ],
        cursor: None,
    });
    if let Some(pile) = sim.owners.get_mut(&back) {
        pile.cells.fill(12);
    }
    for owner in sim.owners.values_mut() {
        if owner.kind == SurfaceKind::MonitorBottom {
            owner.cells.fill(12);
        }
    }
    sim.refresh_ledges_and_caps();
    sim.rebuild_frame();

    let frame = sim.frame();
    assert_eq!(frame.drifts.len(), frame.drift_overhangs.len());
    let back_idx = frame
        .drifts
        .iter()
        .position(|d| d.owner == back)
        .expect("back drift missing");
    assert!(
        frame.drift_overhang(back_idx, 4) <= 2,
        "expected foreground window 2px below back ledge to clamp overhang to <= 2px, got {}",
        frame.drift_overhang(back_idx, 4)
    );
    let bottom_idx = frame
        .drifts
        .iter()
        .position(|d| d.owner.0 >= 0xFFFF_0000_0000_0000)
        .expect("monitor bottom drift missing");
    assert_eq!(
        frame.drift_overhang(bottom_idx, 4),
        0,
        "MonitorBottom fallback surface must suppress bezel overhang"
    );
}

#[test]
fn hidpi_200_percent_drag_and_shake_stay_progressive() {
    let mut sim = Simulation::new(808);
    sim.set_runtime_density_scale(0.0);
    let mon_4k = Rect::new(0, 0, 3840, 2160);
    let win = WindowId(77);
    sim.set_display_scale(2.0);
    sim.set_monitor_scales(vec![(mon_4k, 2.0)]);

    let mut rect = Rect::new(400, 300, 1200, 900);
    sim.apply_scene_with_dt(
        Scene {
            monitors: vec![mon_4k],
            surfaces: vec![WindowSurface::app(win, rect, true)],
            cursor: None,
        },
        1.0 / 30.0,
    );
    if let Some(owner) = sim.owners.get_mut(&win) {
        owner.cells.fill(12);
    }
    let initial_mass = sim.owner_drift_mass(win);

    // 960 physical px/s (480 logical px/s at 200% DPI): exceeds unscaled 850 but <= 850 * 2.0!
    for _ in 0..10 {
        rect = Rect::new(rect.left + 32, rect.top, rect.right + 32, rect.bottom);
        sim.apply_scene_with_dt(
            Scene {
                monitors: vec![mon_4k],
                surfaces: vec![WindowSurface::app(win, rect, true)],
                cursor: None,
            },
            1.0 / 30.0,
        );
    }
    let after_drag_mass = sim.owner_drift_mass(win);
    assert!(
        after_drag_mass >= (initial_mass * 85) / 100,
        "200% HiDPI gentle drag should retain >= 85% mass: initial={initial_mass}, after={after_drag_mass}"
    );

    // Vigorous HiDPI shake (+-36 physical px reversals at 30Hz -> ~2160 physical px/s): sheds clumps progressively while keeping a remnant.
    let mut max_clumps = 0usize;
    for step in 0..8 {
        let offset = if step % 2 == 0 { 36 } else { -36 };
        let srect = Rect::new(
            rect.left + offset,
            rect.top,
            rect.right + offset,
            rect.bottom,
        );
        sim.apply_scene_with_dt(
            Scene {
                monitors: vec![mon_4k],
                surfaces: vec![WindowSurface::app(win, srect, true)],
                cursor: None,
            },
            1.0 / 30.0,
        );
        max_clumps = max_clumps.max(sim.frame().clumps.len());
    }
    let after_shake_mass = sim.owner_drift_mass(win);
    assert!(max_clumps > 0, "HiDPI shake must shed cascade clumps");
    assert!(
        after_shake_mass > 0 && after_shake_mass < after_drag_mass,
        "HiDPI shake should shed progressively while preserving a snow remnant: after_drag={after_drag_mass}, after_shake={after_shake_mass}"
    );
}

#[test]
fn centered_shake_retains_rounded_remnant_across_60_30_10hz_and_two_speeds() {
    for &snapshot_every in &[1usize, 2, 6] {
        for &shake_hz in &[1.8_f32, 3.0] {
            let mut sim = Simulation::new(0x0057_4631);
            sim.set_runtime_density_scale(0.0);
            let screen = monitor_1080p();
            let front_id = WindowId(1);
            let back_id = WindowId(2);
            let mut front_rect = Rect::new(260, 150, 740, 350);
            let back_rect = Rect::new(200, 440, 1080, 650);
            let snapshot_dt = snapshot_every as f32 / 60.0;

            sim.apply_scene_with_dt(
                Scene {
                    monitors: vec![screen],
                    surfaces: vec![
                        WindowSurface::app(front_id, front_rect, true),
                        WindowSurface::app(back_id, back_rect, true),
                    ],
                    cursor: None,
                },
                snapshot_dt,
            );
            if let Some(owner) = sim.owners.get_mut(&front_id) {
                owner.cells.fill(14);
            }
            let pre_shake_mass = sim.owner_drift_mass(front_id);
            assert!(pre_shake_mass > 1000);

            // Centered drag away from screen edges and still above back_rect.
            let mut front_fx = front_rect.left as f32;
            let mut front_fy = front_rect.top as f32;
            for drag_frame in 0..90 {
                front_fx += 160.0 / 90.0;
                front_fy += 45.0 / 90.0;
                front_rect = Rect::new(
                    front_fx.round() as i32,
                    front_fy.round() as i32,
                    front_fx.round() as i32 + 480,
                    front_fy.round() as i32 + 200,
                );
                if drag_frame % snapshot_every == 0 {
                    sim.apply_scene_with_dt(
                        Scene {
                            monitors: vec![screen],
                            surfaces: vec![
                                WindowSurface::app(front_id, front_rect, true),
                                WindowSurface::app(back_id, back_rect, true),
                            ],
                            cursor: None,
                        },
                        snapshot_dt,
                    );
                }
                sim.step(1.0 / 60.0);
            }
            let shake_origin = front_rect;

            let mut peak_chunks = 0usize;
            let mut max_detached = 0usize;
            for frame_i in 0..150 {
                let t = frame_i as f32 / 60.0;
                let dx = (45.0 * (t * std::f32::consts::TAU * shake_hz).sin()).round() as i32;
                front_rect = Rect::new(
                    shake_origin.left + dx,
                    shake_origin.top,
                    shake_origin.right + dx,
                    shake_origin.bottom,
                );
                if frame_i % snapshot_every == 0 {
                    sim.apply_scene_with_dt(
                        Scene {
                            monitors: vec![screen],
                            surfaces: vec![
                                WindowSurface::app(front_id, front_rect, true),
                                WindowSurface::app(back_id, back_rect, true),
                            ],
                            cursor: None,
                        },
                        snapshot_dt,
                    );
                }
                sim.step(1.0 / 60.0);
                peak_chunks = peak_chunks.max(sim.clump_count());
                max_detached = max_detached.max(sim.detached_count());
            }

            let post_shake_mass = sim.owner_drift_mass(front_id);
            let pct = (post_shake_mass as f32 * 100.0) / pre_shake_mass as f32;
            assert!(
                (20.0..=85.0).contains(&pct),
                "expected 20%..=85% rounded remnant for snap_every={snapshot_every} shake_hz={shake_hz}: init={pre_shake_mass}, post={post_shake_mass} ({pct:.1}%)"
            );
            assert!(
                peak_chunks > 0 && max_detached > 0,
                "expected visible falling chunks and powder trails for snap_every={snapshot_every} shake_hz={shake_hz}"
            );

            // Count comb slits inside front drift contour.
            let front_segs: Vec<_> = sim
                .frame()
                .drifts
                .iter()
                .filter(|d| d.owner == front_id)
                .copied()
                .collect();
            let mut comb_slits = 0usize;
            for pair in front_segs.windows(2) {
                if pair[1].x0 - pair[0].x1() <= 3 {
                    comb_slits += 1;
                }
            }
            assert_eq!(
                comb_slits, 0,
                "expected zero 1..=3px comb slits in shaken remnant (snap_every={snapshot_every}, shake_hz={shake_hz})"
            );

            // Close front directly above back -> surviving remnant deposits cleanly onto back.
            let back_before = sim.owner_drift_mass(back_id);
            sim.apply_scene_with_dt(
                Scene {
                    monitors: vec![screen],
                    surfaces: vec![WindowSurface::app(back_id, back_rect, true)],
                    cursor: None,
                },
                snapshot_dt,
            );
            for _ in 0..90 {
                sim.step(1.0 / 60.0);
            }
            let back_after = sim.owner_drift_mass(back_id);
            assert!(
                back_after > back_before + 100,
                "closing upper remnant above lower ledge must increase back drift mass: before={back_before}, after={back_after}"
            );
        }
    }
}

#[test]
fn settled_bank_forms_broad_gentle_domes_without_sharp_triangular_peaks() {
    let mut single_owner = OwnerPile {
        kind: SurfaceKind::AppWindow,
        rect: Rect::new(0, 100, 240, 260),
        anchor_left: 0,
        anchor_top: 100,
        moving: false,
        cells: vec![0u8; 240],
        caps: vec![18u8; 240],
        jitter_stash: Vec::new(),
    };
    deposit_live_snow_pillow(&mut single_owner, 120);
    let single_footprint = single_owner.cells.iter().filter(|&&h| h > 0).count();
    assert!(
        single_footprint >= 23,
        "expected >= 23 non-zero columns from a single center pillow landing, got {single_footprint}"
    );

    let mut owner = OwnerPile {
        kind: SurfaceKind::AppWindow,
        rect: Rect::new(0, 100, 240, 260),
        anchor_left: 0,
        anchor_top: 100,
        moving: false,
        cells: vec![0u8; 240],
        caps: vec![18u8; 240],
        jitter_stash: Vec::new(),
    };
    for step in 0..48usize {
        let hit_x = 40 + ((step * 37) % 160) as i32;
        deposit_live_snow_pillow(&mut owner, hit_x);
    }
    let multi_footprint = owner.cells.iter().filter(|&&h| h > 0).count();
    assert!(
        multi_footprint >= 180,
        "expected broad continuous coverage from multi-point landings, got {multi_footprint}"
    );
    for idx in 1..(owner.cells.len() - 1) {
        let h = owner.cells[idx];
        assert!(
            !(h > owner.cells[idx - 1] && h > owner.cells[idx + 1]),
            "unexpected isolated 1px spike tip at idx={idx}: {:?}",
            &owner.cells[idx - 1..=idx + 1]
        );
    }
    for idx in 3..(owner.cells.len() - 6) {
        let diff = owner.cells[idx].abs_diff(owner.cells[idx + 3]);
        assert!(
            diff <= 2,
            "expected gentle 3-step slope <= 2px at idx={idx}, got diff={diff} ({:?})",
            &owner.cells[idx..=idx + 3]
        );
    }
}

#[test]
fn strong_wind_and_wind_mode_changes_maintain_full_screen_and_upwind_snow_coverage() {
    let mut sim = Simulation::new(0x5749_4E44);
    let screen = Rect::new(0, 0, 1280, 720);
    let taskbar_id = WindowId(10);
    let win_id = WindowId(11);
    sim.apply_scene(Scene {
        monitors: vec![screen],
        surfaces: vec![
            WindowSurface::taskbar(taskbar_id, Rect::new(0, 672, 1280, 720), Edge::Top, true),
            WindowSurface::app(win_id, Rect::new(80, 260, 1200, 560), true),
        ],
        cursor: None,
    });

    let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::Blizzard));
    let _ = sim.apply_command(Command::SetWind(0.9));
    let _ = sim.apply_command(Command::SetWindMode(wf_core::WindMode::Swirling));

    for _ in 0..480 {
        sim.step(1.0 / 30.0);
    }

    let left_flakes = sim.ambient.iter().filter(|f| f.x < 426.0).count();
    let right_flakes = sim.ambient.iter().filter(|f| f.x >= 853.0).count();
    assert!(
        left_flakes >= 12 && right_flakes >= 12,
        "expected full-screen ambient coverage under +0.9 swirling wind: left={left_flakes}, right={right_flakes}"
    );

    let win_cells = &sim.owners[&win_id].cells;
    let left_mass: u32 = win_cells[..win_cells.len() / 3]
        .iter()
        .map(|&h| u32::from(h))
        .sum();
    let right_mass: u32 = win_cells[(win_cells.len() * 2) / 3..]
        .iter()
        .map(|&h| u32::from(h))
        .sum();
    assert!(
        left_mass > 200 && right_mass > 200,
        "upwind/downwind ledge thirds must both accumulate under strong right wind: left={left_mass}, right={right_mass}"
    );

    // Switch wind direction & mode via live commands and clear snow so accumulation must rebuild across thirds.
    let _ = sim.apply_command(Command::ClearSnow);
    let _ = sim.apply_command(Command::SetWind(-0.9));
    let _ = sim.apply_command(Command::SetWindMode(wf_core::WindMode::Gusty));

    // Detached spray particle must also be carried downwind under live auto_spawn wind.
    sim.detached.push(DetachedFlake {
        x: 640.0,
        y: 120.0,
        vx: 0.0,
        vy: 20.0,
        radius: 3.0,
        sprite: 0,
        alpha: 220,
        ttl: 2.0,
        max_ttl: 2.0,
    });

    for _ in 0..480 {
        sim.step(1.0 / 30.0);
    }

    assert!(
        sim.wind_field.effective_wind() < -0.85,
        "wind should finish smoothing to -0.9, got {}",
        sim.wind_field.effective_wind()
    );
    let rev_left_flakes = sim.ambient.iter().filter(|f| f.x < 426.0).count();
    let rev_right_flakes = sim.ambient.iter().filter(|f| f.x >= 853.0).count();
    assert!(
        rev_left_flakes >= 12 && rev_right_flakes >= 12,
        "expected full-screen ambient coverage after switching to -0.9 gusty wind: left={rev_left_flakes}, right={rev_right_flakes}"
    );

    let rev_win_cells = &sim.owners[&win_id].cells;
    let rev_left_mass: u32 = rev_win_cells[..rev_win_cells.len() / 3]
        .iter()
        .map(|&h| u32::from(h))
        .sum();
    let rev_right_mass: u32 = rev_win_cells[(rev_win_cells.len() * 2) / 3..]
        .iter()
        .map(|&h| u32::from(h))
        .sum();
    assert!(
        rev_left_mass > 200 && rev_right_mass > 200,
        "upwind right side and downwind left side must both rebuild after wind reversal: left={rev_left_mass}, right={rev_right_mass}"
    );

    // Keep the probe first while the rest of the simulation can emit more particles.
    sim.detached.clear();
    sim.detached.push(DetachedFlake {
        x: 640.0,
        y: 120.0,
        vx: 0.0,
        vy: 20.0,
        radius: 3.0,
        sprite: 0,
        alpha: 220,
        ttl: 1.5,
        max_ttl: 1.5,
    });
    for _ in 0..15 {
        sim.step(1.0 / 30.0);
    }
    let probe = sim
        .detached
        .first()
        .expect("detached wind probe must survive");
    assert!(
        probe.x < 625.0 && probe.vx < -25.0,
        "expected detached snow to drift strongly with -0.9 wind, got x={} and vx={}",
        probe.x,
        probe.vx
    );
}

#[test]
fn closed_pile_cascade_landing_conserves_released_mass_without_amplification() {
    let cfg = AppConfig {
        accumulation_enabled: true,
        melt_speed: 0.0,
        wind: 0.0,
        snow_depth: 2.0,
        ..AppConfig::default()
    };

    let mut sim = Simulation::with_config(
        0xCA5C_ADEC,
        SimConfig {
            auto_spawn: false,
            ..SimConfig::default()
        },
    );
    sim.apply_config(cfg);

    let upper = WindowId(101);
    let lower = WindowId(102);
    let scene_both = Scene {
        monitors: vec![Rect::new(0, 0, 1280, 720)],
        surfaces: vec![
            WindowSurface::app(upper, Rect::new(360, 180, 760, 320), true),
            WindowSurface::app(lower, Rect::new(160, 480, 1120, 660), true),
        ],
        cursor: None,
    };
    sim.apply_scene_with_dt(scene_both, 1.0 / 30.0);

    let upper_owner = sim.owners.get_mut(&upper).expect("upper owner present");
    let released_mass: u32 = 400 * 10;
    upper_owner.cells.fill(10);
    assert_eq!(
        upper_owner.cells.iter().map(|&h| u32::from(h)).sum::<u32>(),
        released_mass
    );

    let scene_closed = Scene {
        monitors: vec![Rect::new(0, 0, 1280, 720)],
        surfaces: vec![WindowSurface::app(
            lower,
            Rect::new(160, 480, 1120, 660),
            true,
        )],
        cursor: None,
    };
    sim.apply_scene_with_dt(scene_closed, 1.0 / 30.0);
    assert!(sim.clump_count() >= 4);

    let mut landings_observed = Vec::new();
    for tick in 0..180 {
        let prev_mass: u32 = sim.owners[&lower].cells.iter().map(|&h| u32::from(h)).sum();
        sim.step(1.0 / 30.0);
        let next_mass: u32 = sim.owners[&lower].cells.iter().map(|&h| u32::from(h)).sum();
        if next_mass > prev_mass {
            landings_observed.push(tick);
        }
        if sim.clump_count() == 0 {
            break;
        }
    }
    assert_eq!(sim.clump_count(), 0, "all clumps should finish falling");

    let landed_mass: u32 = sim.owners[&lower].cells.iter().map(|&h| u32::from(h)).sum();
    assert!(
        landed_mass > 0 && landed_mass <= released_mass,
        "expected conserved mass (0 < landed <= {released_mass}), got landed={landed_mass}"
    );
    assert!(
        landings_observed.len() >= 2,
        "expected staggered clump impact ticks onto lower ledge, got {landings_observed:?}"
    );
}

#[test]
fn dual_monitor_windward_spawning_balances_monitors_with_zero_interior_seam_spawns() {
    let mut sim = Simulation::new(0xD0A1_1080);
    let m1 = Rect::new(0, 0, 1920, 1080);
    let m2 = Rect::new(1920, 0, 3840, 1080);
    let monitors = [m1, m2];

    // Interior seam edges must never be exposed side-spawn candidates.
    assert!(!exposed_windward_side_segments(m1, &monitors, true).is_empty());
    assert!(exposed_windward_side_segments(m2, &monitors, true).is_empty());
    assert!(exposed_windward_side_segments(m1, &monitors, false).is_empty());
    assert!(!exposed_windward_side_segments(m2, &monitors, false).is_empty());

    sim.apply_scene(Scene {
        monitors: monitors.to_vec(),
        surfaces: vec![],
        cursor: None,
    });
    let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::Blizzard));
    let _ = sim.apply_command(Command::SetWind(0.8));
    let _ = sim.apply_command(Command::SetWindMode(wf_core::WindMode::Swirling));
    // Advance past wind/mode transition before checking steady-state balance.
    for _ in 0..90 {
        sim.step(1.0 / 30.0);
    }

    // Verify 500 live respawns never inject side-edge flakes at the interior monitor seam.
    for _ in 0..500 {
        let f = sim
            .spawn_random_flake(false)
            .expect("spawn_random_flake must succeed");
        if f.y >= 0.0 {
            assert!(
                f.x < 0.0,
                "right-blowing side spawn must occur strictly outside outer left monitor edge, got x={}, y={}",
                f.x,
                f.y
            );
        }
    }

    for _ in 0..600 {
        sim.step(1.0 / 30.0);
    }

    let m1_count = sim.ambient.iter().filter(|f| f.x < 1920.0).count();
    let m2_count = sim.ambient.iter().filter(|f| f.x >= 1920.0).count();
    assert!(
        m1_count > 50 && m2_count > 50,
        "expected substantial flake population on both monitors: m1={m1_count}, m2={m2_count}"
    );
    let ratio = (m1_count as f32) / (m2_count as f32);
    assert!(
        (0.80..=1.25).contains(&ratio),
        "expected Monitor 1 and Monitor 2 flake counts within 80%..=125%, got m1={m1_count}, m2={m2_count} (ratio={ratio:.2})"
    );

    // Reverse wind and cycle through all 4 WindModes without ClearSnow; ensure zero instant jumps.
    let _ = sim.apply_command(Command::SetWind(-0.8));
    for mode in [
        wf_core::WindMode::Steady,
        wf_core::WindMode::Calm,
        wf_core::WindMode::Gusty,
        wf_core::WindMode::Swirling,
    ] {
        let _ = sim.apply_command(Command::SetWindMode(mode));
        for _ in 0..120 {
            let prev_xs: Vec<f32> = sim.ambient.iter().map(|f| f.x).collect();
            sim.step(1.0 / 60.0);
            // Live respawns spawn at y < 0 (top) or x outside [0, 3840] (outer windward side);
            // any flake inside the monitor interior after step moved continuously in-flight.
            for (prev_x, cur) in prev_xs.iter().zip(sim.ambient.iter()) {
                if cur.y >= 0.0 && (0.0..=3840.0).contains(&cur.x) {
                    let dx = (cur.x - *prev_x).abs();
                    assert!(
                        dx < 20.0,
                        "unexpected large single-tick x jump ({dx:.2}) in mode {mode:?}"
                    );
                }
            }
        }
    }

    // After settling under -0.8 Swirling wind, check upwind outer third vs center third density.
    let total = sim.ambient.len().max(1);
    let center_count = sim
        .ambient
        .iter()
        .filter(|f| f.x >= 1280.0 && f.x < 2560.0)
        .count();
    let upwind_right_count = sim.ambient.iter().filter(|f| f.x >= 2560.0).count();
    assert!(
        upwind_right_count * 2 >= center_count && upwind_right_count > total / 6,
        "expected upwind edge third >= 50% of center density: upwind={upwind_right_count}, center={center_count}, total={total}"
    );
}

#[test]
fn hidpi_200_percent_accumulates_proportional_logical_drift_height() {
    let run_at_scale = |scale: f32| -> (f32, u8) {
        let mut sim = Simulation::new(0x4849_4450);
        let w = (1280.0 * scale).round() as i32;
        let h = (720.0 * scale).round() as i32;
        let screen = Rect::new(0, 0, w, h);
        let win_id = WindowId(1);
        let win_rect = Rect::new(
            (200.0 * scale).round() as i32,
            (300.0 * scale).round() as i32,
            (700.0 * scale).round() as i32,
            (500.0 * scale).round() as i32,
        );
        sim.set_display_scale(scale);
        sim.apply_scene(Scene {
            monitors: vec![screen],
            surfaces: vec![WindowSurface::app(win_id, win_rect, true)],
            cursor: None,
        });
        let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::WinterStorm));
        let _ = sim.apply_command(Command::SetWind(0.0));
        let _ = sim.apply_command(Command::SetMeltSpeed(0.0));

        for _ in 0..600 {
            sim.step(1.0 / 60.0);
        }

        let cells = &sim.owners[&win_id].cells;
        let sum: u64 = cells.iter().map(|&c| u64::from(c)).sum();
        let avg_phys = (sum as f32) / (cells.len().max(1) as f32);
        let peak_phys = cells.iter().copied().max().unwrap_or(0);
        (avg_phys, peak_phys)
    };

    let (avg_1x, peak_1x) = run_at_scale(1.0);
    let (avg_2x, peak_2x) = run_at_scale(2.0);
    let logical_1x = avg_1x;
    let logical_2x = avg_2x / 2.0;

    assert!(
        peak_1x >= 6 && peak_2x >= 10,
        "expected substantive physical drifts (and >= 10px at 200% DPI): peak_1x={peak_1x}, peak_2x={peak_2x}"
    );
    let ratio = logical_2x / logical_1x.max(0.01);
    assert!(
        (0.70..=1.30).contains(&ratio),
        "expected 200% DPI mean logical drift height within +/-30% of 100% DPI: logical_1x={logical_1x:.2}, logical_2x={logical_2x:.2} (ratio={ratio:.2})"
    );
}

#[test]
fn snowman_avoids_low_clearance_windows_on_hidpi_taskbar() {
    let mut sim = Simulation::new(0x5A0_C1EA);
    sim.set_display_scale(2.0);
    let screen = Rect::new(0, 0, 2560, 1440);
    // Taskbar baseline at y=1344; low app window bottom at y=1300 leaves only 44px (< 96px @ 200% DPI)
    // across x=[900, 2560), while [0, 868) has full sky clearance.
    let taskbar =
        WindowSurface::taskbar(WindowId(1), Rect::new(0, 1344, 2560, 1440), Edge::Top, true);
    let low_win = WindowSurface::app(WindowId(2), Rect::new(900, 600, 2560, 1300), true);
    sim.apply_scene(Scene {
        monitors: vec![screen],
        surfaces: vec![taskbar, low_win],
        cursor: None,
    });

    let _ = sim.apply_command(Command::TriggerSnowman);
    let frame = sim.frame();
    assert_eq!(frame.snowmen.len(), 1);
    let snowman_x = frame.snowmen[0].x;
    assert!(
        snowman_x < 900.0 - 16.0,
        "expected HiDPI snowman to spawn in clear span outside low window overhang, got x={snowman_x}"
    );
}

#[test]
fn mixed_dpi_100_primary_200_secondary_gives_secondary_2x_snowbank_cap_and_icicles() {
    let mut sim = Simulation::new(0x100_200);
    let primary = Rect::new(0, 0, 1920, 1080);
    let secondary = Rect::new(-3840, 0, 0, 2160);
    sim.set_display_scale(1.0);
    sim.set_monitor_scales(vec![(primary, 1.0), (secondary, 2.0)]);
    let pri_win = WindowSurface::app(WindowId(1), Rect::new(200, 180, 900, 420), true);
    let sec_win = WindowSurface::app(WindowId(2), Rect::new(-3000, 240, -1600, 620), true);
    sim.apply_scene(Scene {
        monitors: vec![primary, secondary],
        surfaces: vec![pri_win, sec_win],
        cursor: None,
    });

    let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::Blizzard));
    let _ = sim.apply_command(Command::SetSnowDepth(1.0));
    let _ = sim.apply_command(Command::SetIntensity(1.0));
    for _ in 0..720 {
        sim.step(1.0 / 30.0);
    }

    let frame = sim.frame();
    let pri_peak = frame
        .drifts
        .iter()
        .filter(|d| d.owner == WindowId(1))
        .filter_map(|d| frame.drift_heights(d))
        .flat_map(|hs| hs.iter().copied())
        .max()
        .unwrap_or(0);
    let sec_peak = frame
        .drifts
        .iter()
        .filter(|d| d.owner == WindowId(2))
        .filter_map(|d| frame.drift_heights(d))
        .flat_map(|hs| hs.iter().copied())
        .max()
        .unwrap_or(0);
    assert!(
        sec_peak > DEFAULT_MAX_DRIFT_HEIGHT && sec_peak > pri_peak,
        "expected 2.0x secondary snowbank taller than 1.0x cap ({DEFAULT_MAX_DRIFT_HEIGHT}) and primary ({pri_peak}), got sec_peak={sec_peak}"
    );

    let sec_ic_max_len = frame
        .icicles
        .iter()
        .filter(|ic| ic.owner == WindowId(2))
        .map(|ic| ic.length)
        .fold(0.0_f32, f32::max);
    assert!(
        sec_ic_max_len > 44.0,
        "expected 2.0x secondary icicles taller than 44px 1.0x cap, got {sec_ic_max_len}"
    );
}

#[test]
fn manual_trigger_snowman_rejects_fully_blocked_taskbar_without_ghost_frame() {
    let mut sim = Simulation::new(0xB10C_ACED);
    let screen = Rect::new(0, 0, 1280, 720);
    let taskbar =
        WindowSurface::taskbar(WindowId(1), Rect::new(0, 672, 1280, 720), Edge::Top, true);
    // Full-width low app window blocks 100% of taskbar vertical headroom.
    let blocker = WindowSurface::app(WindowId(2), Rect::new(0, 100, 1280, 650), true);
    sim.apply_scene(Scene {
        monitors: vec![screen],
        surfaces: vec![taskbar, blocker],
        cursor: None,
    });

    let _ = sim.apply_command(Command::TriggerSnowman);
    assert!(
        sim.frame().snowmen.is_empty(),
        "expected TriggerSnowman on fully blocked taskbar to produce zero ghost frame"
    );
}

#[test]
fn snowplow_snaps_low_hanging_icicles_into_falling_shards() {
    let mut sim = Simulation::new(0x5A99_1C1C);
    let screen = Rect::new(0, 0, 1280, 720);
    let taskbar =
        WindowSurface::taskbar(WindowId(1), Rect::new(0, 672, 1280, 720), Edge::Top, true);
    // Low window hangs 24px above taskbar (y=648), inside snowplow cab/blade sweep.
    let low_win = WindowSurface::app(WindowId(2), Rect::new(220, 420, 460, 648), true);
    // High window far above the taskbar whose icicles must remain untouched.
    let high_win = WindowSurface::app(WindowId(3), Rect::new(720, 120, 960, 320), true);
    sim.apply_scene(Scene {
        monitors: vec![screen],
        surfaces: vec![taskbar, low_win, high_win],
        cursor: None,
    });

    let _ = sim.apply_command(Command::SetToysEnabled(false));
    for _ in 0..320 {
        sim.step(1.0 / 30.0);
    }
    let low_before = sim
        .frame()
        .icicles
        .iter()
        .filter(|ic| ic.owner == WindowId(2))
        .count();
    let high_before = sim
        .frame()
        .icicles
        .iter()
        .filter(|ic| ic.owner == WindowId(3))
        .count();
    assert!(
        low_before > 0 && high_before > 0,
        "expected icicles on both low ({low_before}) and high ({high_before}) windows"
    );

    let _ = sim.apply_command(Command::SetToysEnabled(true));
    sim.trigger_snowplow_for_test();
    let mut saw_shards = false;
    let mut min_low_after = low_before;
    for _ in 0..240 {
        sim.step(1.0 / 30.0);
        if !sim.frame().shards.is_empty() {
            saw_shards = true;
        }
        let cur_low = sim
            .frame()
            .icicles
            .iter()
            .filter(|ic| ic.owner == WindowId(2))
            .count();
        min_low_after = min_low_after.min(cur_low);
    }
    let high_after = sim
        .frame()
        .icicles
        .iter()
        .filter(|ic| ic.owner == WindowId(3))
        .count();
    assert!(
        min_low_after < low_before && saw_shards,
        "expected snowplow to snap low-hanging icicles into shards: before={low_before} min_after={min_low_after} saw_shards={saw_shards}"
    );
    assert_eq!(
        high_after, high_before,
        "high window icicles must remain untouched by taskbar snowplow"
    );
}

#[test]
fn window_straddling_100_and_200_dpi_seam_gets_independent_drift_caps_and_icicle_scales() {
    let mut sim = Simulation::new(0x100_200_5E4);
    let mon_1x = Rect::new(0, 0, 1000, 1000);
    let mon_2x = Rect::new(1000, 0, 2000, 1000);
    sim.set_display_scale(1.0);
    sim.set_monitor_scales(vec![(mon_1x, 1.0), (mon_2x, 2.0)]);

    // Single window straddles [600, 1400) evenly across the 1000px DPI seam.
    let straddler = WindowSurface::app(WindowId(1), Rect::new(600, 200, 1400, 450), true);
    sim.apply_scene(Scene {
        monitors: vec![mon_1x, mon_2x],
        surfaces: vec![straddler],
        cursor: None,
    });

    let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::Blizzard));
    let _ = sim.apply_command(Command::SetSnowDepth(1.0));
    let _ = sim.apply_command(Command::SetIntensity(1.0));
    for _ in 0..720 {
        sim.step(1.0 / 30.0);
    }

    let ledges = sim.exposed_ledges();
    assert!(
        ledges.iter().any(|l| l.x1 <= 1000) && ledges.iter().any(|l| l.x0 >= 1000),
        "expected straddling window top ledge to split at 1000px DPI seam, got {ledges:?}"
    );

    let owner = sim.owners.get(&WindowId(1)).expect("straddler owner pile");
    let left_cap = *owner.caps[..400].iter().max().unwrap_or(&0);
    let right_cap = *owner.caps[400..].iter().max().unwrap_or(&0);
    assert!(
        right_cap >= left_cap * 2 - 2 && right_cap > left_cap,
        "expected right 2.0x half cap ({right_cap}) ~2x left 1.0x half cap ({left_cap})"
    );

    let frame = sim.frame();
    let left_ic_max = frame
        .icicles
        .iter()
        .filter(|ic| ic.owner == WindowId(1) && ic.x < 1000.0)
        .map(|ic| ic.length)
        .fold(0.0_f32, f32::max);
    let right_ic_max = frame
        .icicles
        .iter()
        .filter(|ic| ic.owner == WindowId(1) && ic.x >= 1000.0)
        .map(|ic| ic.length)
        .fold(0.0_f32, f32::max);
    assert!(
        left_ic_max > 0.0 && right_ic_max > 44.0 && right_ic_max > left_ic_max,
        "expected right 2.0x icicles ({right_ic_max}) taller than left 1.0x icicles ({left_ic_max})"
    );
}

#[test]
fn cascade_trail_powder_scales_once_not_squared_at_200_dpi() {
    let mut sim = Simulation::with_config(
        0x200_74A1,
        SimConfig {
            auto_spawn: false,
            ..SimConfig::default()
        },
    );
    let monitor = Rect::new(0, 0, 1920, 1080);
    sim.set_display_scale(2.0);
    sim.set_monitor_scales(vec![(monitor, 2.0)]);

    let id = WindowId(5);
    let top_w = 520;
    sim.apply_scene(Scene {
        monitors: vec![monitor],
        surfaces: vec![WindowSurface::app(
            id,
            Rect::new(400, 200, 400 + top_w, 400),
            true,
        )],
        cursor: None,
    });
    {
        let owner = sim.owners.get_mut(&id).expect("owner pile");
        owner.cells.fill(24);
    }

    // Shake the 2.0x window vigorously so shake chunks fall and emit powder trail flakes.
    for i in 1..=6 {
        let x = if i % 2 == 1 { 560 } else { 400 };
        sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor],
                surfaces: vec![WindowSurface::app(
                    id,
                    Rect::new(x, 200, x + top_w, 400),
                    true,
                )],
                cursor: None,
            },
            1.0 / 30.0,
        );
    }

    let mut observed_radii = Vec::new();
    for _ in 0..20 {
        sim.step(1.0 / 30.0);
        for d in &sim.detached {
            observed_radii.push(d.radius);
        }
    }
    assert!(
        !observed_radii.is_empty(),
        "expected shake chunks to emit detached powder trails"
    );
    let max_r = observed_radii.iter().copied().fold(0.0_f32, f32::max);
    assert!(
        max_r <= 4.5,
        "2.0x trail powder radius must scale 2x (<= 4.5), not 4x (up to 8.8): max_r={max_r}"
    );
}

#[test]
fn vertically_stacked_mixed_dpi_monitors_use_upper_monitor_scale_at_exact_seam() {
    let top_1x = Rect::new(0, 0, 1920, 1080);
    let bottom_2x = Rect::new(0, 1080, 3840, 3240);
    let mut sim = Simulation::new(0x57AC_0108);
    sim.set_display_scale(1.0);
    sim.set_monitor_scales(vec![(top_1x, 1.0), (bottom_2x, 2.0)]);

    // Window snapped to bottom monitor top edge (y = 1080): its snowbank grows upward into y < 1080 (top_1x).
    let id = WindowId(77);
    sim.apply_scene(Scene {
        monitors: vec![top_1x, bottom_2x],
        surfaces: vec![WindowSurface::app(
            id,
            Rect::new(200, 1080, 700, 1480),
            true,
        )],
        cursor: None,
    });
    let cap_at_seam = sim.owners[&id].caps[250];
    let cap_1x = sim.drift_cap_for_scale(1.0);
    let cap_2x = sim.drift_cap_for_scale(2.0);
    assert_eq!(cap_at_seam, cap_1x);
    assert!(cap_1x < cap_2x);
}

#[test]
fn stacked_seam_ambient_and_cascade_deposit_use_upper_monitor_scale() {
    let top_1x = Rect::new(0, 0, 1920, 1080);
    let bottom_2x = Rect::new(0, 1080, 3840, 3240);
    let mut sim = Simulation::with_config(
        0x57AC_DE90,
        SimConfig {
            auto_spawn: true,
            flakes_per_megapixel: 0.0,
            min_flakes: 0,
            max_flakes: 0,
            enable_monitor_bottom_fallback: false,
            ..SimConfig::default()
        },
    );
    sim.set_display_scale(1.0);
    sim.set_monitor_scales(vec![(top_1x, 1.0), (bottom_2x, 2.0)]);

    let win_id = WindowId(78);
    sim.apply_scene(Scene {
        monitors: vec![top_1x, bottom_2x],
        surfaces: vec![WindowSurface::app(
            win_id,
            Rect::new(200, 1080, 700, 1480),
            true,
        )],
        cursor: None,
    });

    // Inject an ambient flake directly above x=450 (col 250) on the y=1080 seam;
    // 1x pillow radius is 11px [239..=261], whereas 2x scales to ~22px [228..=272].
    sim.ambient.clear();
    sim.ambient.push(AmbientFlake {
        x: 450.2,
        y: 1079.5,
        vx: 0.0,
        vy: 60.0,
        sway_phase: 0.0,
        sway_amp: 0.0,
        radius: 2.5,
        base_radius: Some(2.5),
        sprite: 0,
        alpha: 240,
        pass_through: false,
        depth: DepthLayer::Mid,
        rotation_rad: 0.0,
        rot_speed: 0.0,
        flutter_phase: 0.0,
    });
    // Also seed a falling cascade clump at x~300 (col 100) right above y=1080.
    let mut rng = SplitMix64::new(0xC0C0);
    sim.cascade
        .spawn_from_closed_pile_scaled(1072, 298, &[4u8; 4], 1.0, &mut rng);

    for _ in 0..8 {
        sim.step(1.0 / 30.0);
    }
    let owner = &sim.owners[&win_id];
    assert!(owner.cells[250] > 0, "ambient seam hit must deposit");
    assert_eq!(
        owner.cells[234], 0,
        "stacked-seam ambient deposit must use 1x upper-monitor width, not 2x"
    );
    assert!(owner.cells[100] > 0, "cascade clump seam hit must deposit");
    let clump_half_span = owner.cells[70..131]
        .iter()
        .enumerate()
        .filter(|&(_, &h)| h > 0)
        .map(|(i, _)| (i as i32 - 30).abs())
        .max()
        .unwrap_or(0);
    assert!(
        clump_half_span <= 14,
        "cascade clump footprint at y=1080 seam must use 1x width, got half-span {clump_half_span}"
    );
}

#[test]
fn ambient_flake_reaches_tapered_open_end_shoulder_before_settling() {
    let screen = Rect::new(0, 0, 1920, 1080);
    let mut sim = Simulation::with_config(
        0x540B_1E75,
        SimConfig {
            auto_spawn: true,
            flakes_per_megapixel: 0.0,
            min_flakes: 0,
            max_flakes: 0,
            enable_monitor_bottom_fallback: false,
            ..SimConfig::default()
        },
    );
    let win = WindowId(88);
    sim.apply_scene(Scene {
        monitors: vec![screen],
        surfaces: vec![WindowSurface::app(win, Rect::new(100, 300, 400, 600), true)],
        cursor: None,
    });
    {
        let owner = sim.owners.get_mut(&win).expect("window pile must exist");
        for slot in &mut owner.cells[20..80] {
            *slot = 24;
        }
    }
    sim.rebuild_frame();

    // Near open left edge col 20 (x = 120): raw height is 24 (crest at y = 276),
    // but visual quarter-sine shoulder lowers the visible crest well below y = 276.
    // Starting a flake at y = 274.5 and stepping across y = 276 -> 279.5 must NOT stop at raw 276!
    sim.ambient.clear();
    sim.ambient.push(AmbientFlake {
        x: 120.2,
        y: 274.5,
        vx: 0.0,
        vy: 150.0,
        sway_phase: 0.0,
        sway_amp: 0.0,
        radius: 2.0,
        base_radius: Some(2.0),
        sprite: 0,
        alpha: 230,
        pass_through: false,
        depth: DepthLayer::Mid,
        rotation_rad: 0.0,
        rot_speed: 0.0,
        flutter_phase: 0.0,
    });
    sim.step(1.0 / 30.0);
    assert_eq!(
        sim.ambient.len(),
        1,
        "flake at open shoulder must descend past raw height before reaching tapered contour"
    );
    assert!(
        sim.ambient[0].y > 276.5,
        "expected flake to pass raw height y=276 toward tapered shoulder, got y={}",
        sim.ambient[0].y
    );
}

#[test]
fn diagonal_flakes_land_when_entering_a_rising_shoulder() {
    for (start_x, vx) in [(120.2, 390.0), (179.8, -390.0)] {
        let mut sim = Simulation::with_config(
            0x540B_1E75,
            SimConfig {
                flakes_per_megapixel: 0.0,
                min_flakes: 0,
                max_flakes: 0,
                enable_monitor_bottom_fallback: false,
                ..SimConfig::default()
            },
        );
        let win = WindowId(90);
        sim.apply_scene(Scene {
            monitors: vec![Rect::new(0, 0, 1920, 1080)],
            surfaces: vec![WindowSurface::app(win, Rect::new(100, 300, 400, 600), true)],
            cursor: None,
        });
        sim.owners.get_mut(&win).expect("window pile").cells[20..80].fill(12);
        let mass_before = sim.owner_drift_mass(win);
        sim.ambient.push(AmbientFlake {
            x: start_x,
            y: 290.0,
            vx,
            vy: 150.0,
            sway_phase: 0.0,
            sway_amp: 0.0,
            radius: 2.0,
            base_radius: Some(2.0),
            sprite: 0,
            alpha: 230,
            pass_through: false,
            depth: DepthLayer::Mid,
            rotation_rad: 0.0,
            rot_speed: 0.0,
            flutter_phase: 0.0,
        });

        sim.step_ambient(1.0 / 30.0);

        assert!(
            sim.owner_drift_mass(win) > mass_before,
            "diagonal flake from x={start_x} tunneled into the rising crest"
        );
    }
}

#[test]
fn leftward_snowfall_requires_entering_the_half_open_ledge() {
    let mut sim = Simulation::new(0);
    let win = WindowId(91);
    sim.apply_scene(Scene {
        monitors: vec![Rect::new(0, 0, 800, 600)],
        surfaces: vec![WindowSurface::app(win, Rect::new(100, 300, 400, 500), true)],
        cursor: None,
    });
    let ledge = sim.exposed_ledges[0];

    let owner = sim.owners.get_mut(&win).expect("window pile");
    assert_eq!(
        swept_drift_hit(&ledge, owner, (401.0, 299.0), (399.0, 301.0), 0.5),
        None,
        "the flake reaches the baseline while still outside the ledge"
    );
    assert_eq!(
        swept_drift_hit(&ledge, owner, (401.0, 297.0), (399.0, 301.0), 0.75),
        Some((0.75, 399)),
        "the flake enters the ledge before reaching the baseline"
    );

    let short_bank_start = owner.cells.len() - 8;
    owner.cells[short_bank_start..].fill(12);
    let end_height = visible_crest_height_at(&owner.cells, owner.cells.len() - 1, ledge.max_height);
    assert!(end_height > 1, "the right end must be above the baseline");
    let inside_crest = 300.0 - f32::from(end_height) + 1.0;
    assert_eq!(
        swept_drift_hit(&ledge, owner, (400.0, inside_crest), (399.0, 300.0), 1.0),
        Some((0.0, 399)),
        "a flake starting outside can enter the side of the drift immediately"
    );

    owner.cells.fill(12);
    assert_eq!(
        swept_drift_hit(&ledge, owner, (240.25, 290.0), (241.25, 291.0), 10.0),
        None,
        "crossing a column boundary within a uniform drift is not a new contact"
    );
}

#[test]
fn interior_jagged_crest_contact_matches_smoothed_contour_within_one_pixel() {
    let screen = Rect::new(0, 0, 1920, 1080);
    let mut sim = Simulation::with_config(
        0x591C_E157,
        SimConfig {
            auto_spawn: true,
            flakes_per_megapixel: 0.0,
            min_flakes: 0,
            max_flakes: 0,
            enable_monitor_bottom_fallback: false,
            ..SimConfig::default()
        },
    );
    let win = WindowId(89);
    sim.apply_scene(Scene {
        monitors: vec![screen],
        surfaces: vec![WindowSurface::app(win, Rect::new(100, 300, 400, 600), true)],
        cursor: None,
    });
    {
        let owner = sim.owners.get_mut(&win).expect("window pile must exist");
        for slot in &mut owner.cells[20..80] {
            *slot = 2;
        }
        // Single 20px spike at col 50 flanked by 2px neighbors: rendered 15-tap crest is ~12.76px (y ~ 287.24).
        owner.cells[50] = 20;
    }
    sim.rebuild_frame();

    let mass_before: u32 = sim.owners[&win].cells[20..80]
        .iter()
        .map(|&h| u32::from(h))
        .sum();
    sim.ambient.clear();
    sim.ambient.push(AmbientFlake {
        x: 150.2,
        y: 279.0, // already above raw 20px (y=280), must pass through y=280 without floating contact
        vx: 0.0,
        vy: 150.0,
        sway_phase: 0.0,
        sway_amp: 0.0,
        radius: 2.0,
        base_radius: Some(2.0),
        sprite: 0,
        alpha: 230,
        pass_through: false,
        depth: DepthLayer::Mid,
        rotation_rad: 0.0,
        rot_speed: 0.0,
        flutter_phase: 0.0,
    });
    sim.step(1.0 / 60.0); // moves ~2.5px -> y ~ 281.5 (passed raw 280 crest line cleanly!)
    assert_eq!(sim.ambient.len(), 1);
    assert!(
        sim.ambient[0].y > 280.5,
        "flake above jagged 20px spike must descend past y=280 raw top, got y={}",
        sim.ambient[0].y
    );

    // Step across smoothed ~287px crest until landing deposits at x=150.
    for _ in 0..8 {
        sim.step(1.0 / 60.0);
    }
    let mass_after: u32 = sim.owners[&win].cells[20..80]
        .iter()
        .map(|&h| u32::from(h))
        .sum();
    assert!(
        mass_after > mass_before,
        "flake must settle and deposit mass near the smoothed spike crest (before={mass_before}, after={mass_after})"
    );
}

#[test]
fn long_run_10000_step_deterministic_stability_with_toys_icicles_and_closes() {
    #[derive(Debug, PartialEq)]
    struct SoakCheckpoint {
        drifts: Vec<DriftSegment>,
        contour: Vec<u8>,
        icicles: Vec<Icicle>,
        flake_count: usize,
        clump_count: usize,
    }

    fn run_soak(seed: u64) -> Vec<SoakCheckpoint> {
        let m_left = Rect::new(0, 0, 1920, 1080);
        let m_right = Rect::new(1920, 0, 5760, 2160);
        let mut sim = Simulation::new(seed);
        sim.set_display_scale(1.0);
        sim.set_monitor_scales(vec![(m_left, 1.0), (m_right, 2.0)]);
        let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::WinterStorm));
        let _ = sim.apply_command(Command::SetToysEnabled(true));
        let _ = sim.apply_command(Command::SetIciclesEnabled(true));

        let mut win1_closed = false;
        let mut checkpoints = Vec::new();
        for tick in 0..10_000usize {
            if tick == 4_000 {
                win1_closed = true;
            } else if tick == 6_000 {
                win1_closed = false;
            }
            let x_shift = ((tick / 60) % 10) as i32 * 4;
            let mut surfaces = vec![
                WindowSurface::taskbar(
                    WindowId(1),
                    Rect::new(0, 1032, 1920, 1080),
                    Edge::Top,
                    true,
                ),
                WindowSurface::taskbar(
                    WindowId(2),
                    Rect::new(1920, 2064, 5760, 2160),
                    Edge::Top,
                    true,
                ),
                WindowSurface::app(
                    WindowId(20),
                    Rect::new(1600 + x_shift, 300, 2400 + x_shift, 700),
                    true,
                ),
            ];
            if !win1_closed {
                surfaces.push(WindowSurface::app(
                    WindowId(10),
                    Rect::new(220, 180, 760, 500),
                    true,
                ));
            }
            sim.apply_scene_with_dt(
                Scene {
                    monitors: vec![m_left, m_right],
                    surfaces,
                    cursor: None,
                },
                1.0 / 60.0,
            );
            if tick % 300 == 120 {
                let _ = sim.apply_command(Command::TriggerSnowman);
            } else if tick % 300 == 240 {
                let _ = sim.apply_command(Command::TriggerSnowplow);
            }
            let phase = tick % 400;
            if (50..66).contains(&phase) {
                let step = (phase - 50) as i32;
                sim.apply_cursor(
                    Some(CursorSample {
                        x: 260 + step * 24,
                        y: 180,
                        active: true,
                    }),
                    1.0 / 60.0,
                );
            } else if phase == 66 {
                sim.apply_cursor(None, 1.0 / 60.0);
            }
            sim.step(1.0 / 60.0);
            let frame = sim.frame();
            assert!(
                frame
                    .flakes
                    .iter()
                    .all(|f| f.x.is_finite() && f.y.is_finite() && f.radius.is_finite())
            );
            assert!(frame.clumps.len() <= cascade::MAX_CLUMPS);
            assert!(
                frame
                    .icicles
                    .iter()
                    .all(|ic| ic.x.is_finite() && ic.length.is_finite())
            );
            assert!(
                frame
                    .snowplows
                    .iter()
                    .all(|p| p.x.is_finite() && p.baseline_y.is_finite())
            );
            assert!(
                frame
                    .snowmen
                    .iter()
                    .all(|m| m.x.is_finite() && m.baseline_y.is_finite())
            );
            if tick % 2500 == 2499 {
                checkpoints.push(SoakCheckpoint {
                    drifts: frame.drifts.to_vec(),
                    contour: frame.drift_contour.to_vec(),
                    icicles: frame.icicles.to_vec(),
                    flake_count: frame.flakes.len(),
                    clump_count: frame.clumps.len(),
                });
            }
        }
        checkpoints
    }

    let run_a = run_soak(0xA10_10000);
    let run_b = run_soak(0xA10_10000);
    assert_eq!(run_a.len(), 4);
    assert_eq!(
        run_a, run_b,
        "10,000-step soak must remain bit-deterministic across periodic checkpoints and contours"
    );
}

#[test]
fn fifty_window_icicle_stress_respects_bounds_and_caps() {
    let screen = Rect::new(0, 0, 3840, 2160);
    let mut sim = Simulation::new(0x50_1C1C);
    sim.set_display_scale(2.0);
    sim.set_monitor_scales(vec![(screen, 2.0)]);
    let _ = sim.apply_command(Command::SetIciclesEnabled(true));

    let mut surfaces: Vec<WindowSurface> = (0..50usize)
        .map(|i| {
            let col = (i % 10) as i32;
            let row = (i / 10) as i32;
            let l = 40 + col * 360;
            let t = 40 + row * 380;
            WindowSurface::app(
                WindowId(100 + i as u64),
                Rect::new(l, t, l + 320, t + 300),
                true,
            )
        })
        .collect();
    // Place an overlapping foreground window covering the right half of window #0 (y=340, x=200..360).
    surfaces.insert(
        0,
        WindowSurface::app(WindowId(999), Rect::new(200, 120, 420, 420), true),
    );
    sim.apply_scene(Scene {
        monitors: vec![screen],
        surfaces: surfaces.clone(),
        cursor: None,
    });
    for _ in 0..400 {
        sim.step(1.0 / 30.0);
    }
    let icicle_frame = sim.frame().icicles;
    assert!(!icicle_frame.is_empty());
    assert!(icicle_frame.len() <= icicles::MAX_ICICLES);
    assert!(icicle_frame.iter().all(|ic| {
        ic.length.is_finite() && ic.length > 0.0 && screen.contains(ic.x.round() as i32, ic.root_y)
    }));
    // Check per-window icicle cap (at most 12 per bottom edge) across the disjoint grid windows.
    for i in 1..50usize {
        let col = (i % 10) as i32;
        let row = (i / 10) as i32;
        let l = 40 + col * 360;
        let y = 40 + row * 380 + 300;
        let count = icicle_frame
            .iter()
            .filter(|ic| ic.root_y == y && ic.x >= l as f32 && ic.x < (l + 320) as f32)
            .count();
        assert!(
            count <= 12,
            "window {i} exceeded per-owner cap of 12 icicles: {count}"
        );
    }
    // Verify no icicle roots appear along the foreground-occluded portion of window #0's bottom edge (y=340, x>=200).
    assert!(
        !icicle_frame
            .iter()
            .any(|ic| ic.root_y == 340 && ic.x >= 200.0 && ic.x <= 360.0),
        "icicles must not root inside foreground-occluded portion of bottom edge"
    );

    // Drop half the windows cleanly -> snapped icicles convert to finite shards without panic.
    sim.apply_scene(Scene {
        monitors: vec![screen],
        surfaces: surfaces.into_iter().step_by(2).collect(),
        cursor: None,
    });
    sim.step(1.0 / 30.0);
    let shards = sim.frame().shards;
    assert!(
        !shards.is_empty(),
        "removing populated windows must emit falling shards"
    );
    assert!(
        shards
            .iter()
            .all(|s| s.x.is_finite() && s.y.is_finite() && s.length.is_finite())
    );
}

#[test]
fn thousand_flake_blizzard_budget_maintains_bounds_and_invariants() {
    let m4k = Rect::new(0, 0, 3840, 2160);
    let mut sim = Simulation::new(0xB112_1000);
    let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::Blizzard));
    sim.set_display_scale(1.0);
    sim.set_monitor_scales(vec![(m4k, 1.0)]);

    let surfaces = vec![
        WindowSurface::taskbar(WindowId(1), Rect::new(0, 2112, 3840, 2160), Edge::Top, true),
        WindowSurface::app(WindowId(2), Rect::new(300, 300, 1200, 900), true),
        WindowSurface::app(WindowId(3), Rect::new(1500, 420, 2600, 1180), true),
    ];
    for tick in 0..300usize {
        let cx = 360 + ((tick as i32 * 18) % 800);
        sim.apply_scene_with_dt(
            Scene {
                monitors: vec![m4k],
                surfaces: surfaces.clone(),
                cursor: Some(CursorSample {
                    x: cx,
                    y: 300,
                    active: true,
                }),
            },
            1.0 / 60.0,
        );
        sim.step(1.0 / 60.0);
    }
    let ambient_count = sim.ambient_flake_count();
    assert!(
        (500..=1000).contains(&ambient_count),
        "expected ~500..=1000 ambient flakes under 4K Blizzard preset, got {ambient_count}"
    );
    let frame = sim.frame();
    assert!(
        frame
            .flakes
            .iter()
            .all(|f| f.x.is_finite() && f.y.is_finite() && f.radius > 0.0 && f.radius.is_finite())
    );
    assert!(
        frame
            .icicles
            .iter()
            .all(|ic| ic.x.is_finite() && ic.length.is_finite() && ic.length > 0.0)
    );
}

#[test]
fn steady_state_apply_scene_and_step_preserves_scratch_capacities() {
    let monitor = Rect::new(0, 0, 1920, 1080);
    let mut sim = Simulation::new(0x57EA_D703);
    let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::WinterStorm));
    let _ = sim.apply_command(Command::SetToysEnabled(true));
    let _ = sim.apply_command(Command::SetIciclesEnabled(true));

    let scene = Scene {
        monitors: vec![monitor],
        surfaces: vec![
            WindowSurface::taskbar(WindowId(1), Rect::new(0, 1032, 1920, 1080), Edge::Top, true),
            WindowSurface::app(WindowId(10), Rect::new(220, 180, 900, 620), true),
            WindowSurface::app(WindowId(11), Rect::new(980, 260, 1580, 740), true),
        ],
        cursor: None,
    };

    // Warm up flakes, drifts, icicles, toys, and all scratch buffers to full equilibrium (720 ticks / 12s).
    for tick in 0..720usize {
        if tick == 90 {
            let _ = sim.apply_command(Command::TriggerSnowman);
        } else if tick == 240 {
            let _ = sim.apply_command(Command::TriggerSnowplow);
        }
        sim.apply_scene_ref_with_dt(&scene, 1.0 / 60.0);
        sim.step(1.0 / 60.0);
    }

    let cap_ledges = sim.exposed_ledges.capacity();
    let cap_icicle_edges = sim.icicles.exposed_edges().len();
    let cap_cuts = sim.scratch_cuts.capacity();
    let cap_intervals = sim.scratch_intervals.capacity();
    let cap_intervals_next = sim.scratch_intervals_next.capacity();
    let cap_hits = sim.scratch_hits.capacity();
    let cap_respawns = sim.scratch_respawns.capacity();
    let cap_removals = sim.scratch_removals.capacity();
    let cap_owner_order = sim.scratch_owner_order.capacity();
    let cap_vanished = sim.scratch_vanished_ids.capacity();
    let cap_landed = sim.scratch_landed_hits.capacity();
    let cap_scene_surf = sim.scratch_effective_scene.surfaces.capacity();

    for _ in 0..300 {
        sim.apply_scene_ref_with_dt(&scene, 1.0 / 60.0);
        sim.step(1.0 / 60.0);
    }

    assert_eq!(sim.exposed_ledges.capacity(), cap_ledges);
    assert_eq!(sim.icicles.exposed_edges().len(), cap_icicle_edges);
    assert_eq!(sim.scratch_cuts.capacity(), cap_cuts);
    assert_eq!(sim.scratch_intervals.capacity(), cap_intervals);
    assert_eq!(sim.scratch_intervals_next.capacity(), cap_intervals_next);
    assert_eq!(sim.scratch_hits.capacity(), cap_hits);
    assert_eq!(sim.scratch_respawns.capacity(), cap_respawns);
    assert_eq!(sim.scratch_removals.capacity(), cap_removals);
    assert_eq!(sim.scratch_owner_order.capacity(), cap_owner_order);
    assert_eq!(sim.scratch_vanished_ids.capacity(), cap_vanished);
    assert_eq!(sim.scratch_landed_hits.capacity(), cap_landed);
    assert_eq!(
        sim.scratch_effective_scene.surfaces.capacity(),
        cap_scene_surf
    );
}

#[test]
fn cursor_swipe_through_window_icicles_shatters_them_into_shards() {
    let mut sim = Simulation::new(0x5A47_1C1C);
    let monitor = monitor_1080p();
    let win = WindowSurface::app(WindowId(1), Rect::new(200, 160, 1000, 420), true);
    sim.apply_scene(Scene {
        monitors: vec![monitor],
        surfaces: vec![win],
        cursor: None,
    });
    let _ = sim.apply_command(Command::SetIciclesEnabled(true));
    let _ = sim.apply_command(Command::SetCursorBrushEnabled(true));

    for _ in 0..240 {
        sim.step(1.0 / 30.0);
    }
    let before = sim.frame().icicles.to_vec();
    assert!(
        !before.is_empty(),
        "expected icicles to grow along bottom edge"
    );
    let target = before[0];
    let tx = target.x.round() as i32;
    let ty = target.root_y + (target.length * 0.5).round().max(2.0) as i32;

    sim.apply_cursor(
        Some(CursorSample {
            x: tx - 22,
            y: ty,
            active: true,
        }),
        1.0 / 60.0,
    );
    sim.apply_cursor(
        Some(CursorSample {
            x: tx + 22,
            y: ty,
            active: true,
        }),
        1.0 / 60.0,
    );

    let frame = sim.frame();
    assert!(
        frame.icicles.len() < before.len(),
        "expected cursor swipe to shatter at least one icicle (before={}, after={})",
        before.len(),
        frame.icicles.len()
    );
    assert!(
        !frame.shards.is_empty(),
        "expected shattered icicle to produce falling shards"
    );
}

#[test]
fn desktop_icons_accumulate_capped_snow_occlude_behind_windows_and_never_spawn_icicles_or_toys() {
    let mut sim = Simulation::new(0xDEC0_1C04);
    let monitor = monitor_1080p();
    let app = WindowSurface::app(WindowId(1), Rect::new(200, 180, 620, 520), true);
    let taskbar =
        WindowSurface::taskbar(WindowId(2), Rect::new(0, 1032, 1920, 1080), Edge::Top, true);
    let exposed_icon =
        WindowSurface::desktop_icon(WindowId(101), Rect::new(1100, 180, 1180, 260), true);
    let occluded_icon =
        WindowSurface::desktop_icon(WindowId(102), Rect::new(300, 260, 380, 340), true);

    sim.apply_scene(Scene {
        monitors: vec![monitor],
        surfaces: vec![app, taskbar, exposed_icon, occluded_icon],
        cursor: None,
    });
    let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::WinterStorm));
    let _ = sim.apply_command(Command::SetIciclesEnabled(true));
    let _ = sim.apply_command(Command::SetToysEnabled(true));
    let _ = sim.apply_command(Command::TriggerSnowman);

    for _ in 0..420 {
        sim.step(1.0 / 30.0);
    }

    let frame = sim.frame();
    let mut exposed_max = 0u8;
    let mut occluded_max = 0u8;
    for seg in frame.drifts {
        let peak = frame
            .drift_heights(seg)
            .and_then(|s| s.iter().copied().max())
            .unwrap_or(0);
        if seg.owner == exposed_icon.id {
            exposed_max = exposed_max.max(peak);
        } else if seg.owner == occluded_icon.id {
            occluded_max = occluded_max.max(peak);
        }
    }

    assert!(
        exposed_max > 0 && exposed_max <= 9,
        "exposed desktop icon should grow a capped miniature snow cap (got {exposed_max})"
    );
    assert_eq!(
        occluded_max, 0,
        "desktop icon covered by an app window must remain bare"
    );
    assert!(
        frame
            .icicles
            .iter()
            .all(|ic| ic.owner != exposed_icon.id && ic.owner != occluded_icon.id),
        "desktop icons must never grow icicles"
    );
    assert!(
        frame
            .snowmen
            .iter()
            .all(|sm| (sm.baseline_y - taskbar.rect.top as f32).abs() <= 1.0),
        "snowmen must stay on the taskbar and never spawn on desktop icons"
    );
}

#[test]
fn independent_snowman_and_snowplow_toggles_control_each_toy_separately() {
    let mut sim = Simulation::new(0x7015_0001);
    let monitor = monitor_1080p();
    let taskbar =
        WindowSurface::taskbar(WindowId(1), Rect::new(0, 1032, 1920, 1080), Edge::Top, true);
    sim.apply_scene(Scene {
        monitors: vec![monitor],
        surfaces: vec![taskbar],
        cursor: None,
    });

    let _ = sim.apply_command(Command::SetSnowplowEnabled(false));
    let _ = sim.apply_command(Command::TriggerSnowman);
    let _ = sim.apply_command(Command::TriggerSnowplow);
    for _ in 0..20 {
        sim.step(1.0 / 30.0);
    }
    assert_eq!(sim.frame().snowmen.len(), 1);
    assert!(sim.frame().snowplows.is_empty());

    let _ = sim.apply_command(Command::SetSnowmanEnabled(false));
    let _ = sim.apply_command(Command::SetSnowplowEnabled(true));
    let _ = sim.apply_command(Command::TriggerSnowplow);
    let _ = sim.apply_command(Command::TriggerSnowman);
    for _ in 0..20 {
        sim.step(1.0 / 30.0);
    }
    assert!(sim.frame().snowmen.is_empty());
    assert_eq!(sim.frame().snowplows.len(), 1);
}

#[test]
fn desktop_icons_toggle_clears_and_restores_icon_snow_without_affecting_windows() {
    let mut sim = Simulation::new(0xDEC0_7066);
    let monitor = monitor_1080p();
    let app = WindowSurface::app(WindowId(1), Rect::new(160, 160, 560, 420), true);
    let icon = WindowSurface::desktop_icon(WindowId(101), Rect::new(1100, 180, 1180, 260), true);
    sim.apply_scene(Scene {
        monitors: vec![monitor],
        surfaces: vec![app, icon],
        cursor: None,
    });
    let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::WinterStorm));

    for _ in 0..360 {
        sim.step(1.0 / 30.0);
    }
    let icon_height_before: usize = sim
        .frame()
        .drifts
        .iter()
        .filter(|seg| seg.owner == icon.id)
        .map(|seg| seg.contour_len as usize)
        .sum();
    let win_height_before: usize = sim
        .frame()
        .drifts
        .iter()
        .filter(|seg| seg.owner == app.id)
        .map(|seg| seg.contour_len as usize)
        .sum();
    assert!(icon_height_before > 0);
    assert!(win_height_before > 0);

    let _ = sim.apply_command(Command::SetDesktopIconsEnabled(false));
    assert_eq!(
        sim.frame()
            .drifts
            .iter()
            .filter(|seg| seg.owner == icon.id)
            .count(),
        0,
        "disabling desktop icons should immediately clear icon snow"
    );
    assert!(
        sim.frame().drifts.iter().any(|seg| seg.owner == app.id),
        "window drifts must remain intact when disabling desktop icons"
    );

    let _ = sim.apply_command(Command::SetDesktopIconsEnabled(true));
    for _ in 0..360 {
        sim.step(1.0 / 30.0);
    }
    assert!(
        sim.frame().drifts.iter().any(|seg| seg.owner == icon.id),
        "re-enabling desktop icons should allow icon snow caps to regrow"
    );
}

#[test]
fn trigger_snowman_command_builds_multiple_companions_across_taskbar() {
    let mut sim = Simulation::new(0x5A0_3333);
    let monitor = monitor_1080p();
    let taskbar =
        WindowSurface::taskbar(WindowId(1), Rect::new(0, 1032, 1920, 1080), Edge::Top, true);
    sim.apply_scene(Scene {
        monitors: vec![monitor],
        surfaces: vec![taskbar],
        cursor: None,
    });

    for expected in 1..=3 {
        let _ = sim.apply_command(Command::TriggerSnowman);
        assert_eq!(sim.frame().snowmen.len(), expected);
    }

    for _ in 0..80 {
        sim.step(0.05);
    }
    let frame = sim.frame();
    assert_eq!(frame.snowmen.len(), 3);
    assert!(
        frame
            .snowmen
            .iter()
            .all(|m| m.pose == wf_core::SnowmanPose::Idle
                && m.visible_tiers == 3
                && m.tier_radii == crate::toys::BASE_TIER_RADII)
    );
}

#[test]
fn live_snowbank_builds_organic_rolling_contour_and_wind_spindrift() {
    let mut sim = Simulation::new(0x00D0_E540);
    let monitor = monitor_1080p();
    let app = WindowSurface::app(WindowId(42), Rect::new(220, 220, 760, 560), true);
    sim.apply_scene(Scene {
        monitors: vec![monitor],
        surfaces: vec![app],
        cursor: None,
    });
    let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::WinterStorm));

    let mut max_detached_count = 0usize;
    for _ in 0..720 {
        sim.step(1.0 / 30.0);
        max_detached_count = max_detached_count.max(sim.detached.len());
    }

    let owner = sim
        .owners
        .get(&app.id)
        .expect("app owner pile should exist");
    let interior = &owner.cells[50..490];
    let min_h = *interior.iter().min().unwrap_or(&0);
    let max_h = *interior.iter().max().unwrap_or(&0);
    assert!(
        max_h > 0 && max_h - min_h >= 3,
        "expected organic rolling interior mounds instead of flat slab: min={min_h}, max={max_h}"
    );
    for (idx, (&cell, &cap)) in owner.cells.iter().zip(owner.caps.iter()).enumerate() {
        assert!(
            cell <= cap,
            "column {idx} exceeded hard occlusion/DPI cap: cell={cell}, cap={cap}"
        );
    }
    assert!(
        max_detached_count > 0 && !sim.frame().flakes.is_empty(),
        "expected brisk wind over built snowbank to emit landing/spindrift particles (max_detached={max_detached_count})"
    );
}

#[test]
fn winter_storm_spawns_translucent_hero_dendrites_and_fine_far_specks() {
    let mut sim = Simulation::new(0xF1AF_5104);
    let monitor = monitor_1080p();
    sim.apply_scene(Scene {
        monitors: vec![monitor],
        surfaces: Vec::new(),
        cursor: None,
    });
    let _ = sim.apply_command(Command::SetPreset(wf_core::WeatherPreset::WinterStorm));
    for _ in 0..30 {
        sim.step(1.0 / 30.0);
    }

    let flakes = sim.frame().flakes;
    let far_specks = flakes
        .iter()
        .filter(|f| f.depth == wf_core::DepthLayer::Far && f.radius <= 2.2)
        .count();
    let hero_dendrites = flakes
        .iter()
        .filter(|f| {
            f.depth == wf_core::DepthLayer::Mid
                && matches!(f.sprite, 4 | 7)
                && f.radius >= 7.0
                && f.alpha <= 170
        })
        .count();

    assert!(
        far_specks >= 20,
        "expected abundant fine background sky specks (Far <= 2.2px), got {far_specks}"
    );
    assert!(
        hero_dendrites >= 1,
        "expected translucent oversized dendrite crystals (Mid sprite 4|7, r>=7, a<=170), got {hero_dendrites}"
    );
}

#[test]
fn slow_drag_sheds_less_snow_than_fast_accelerated_drag() {
    let win = WindowId(9901);
    let monitor = monitor_1080p();
    let setup = |seed: u64| -> Simulation {
        let mut sim = Simulation::new(seed);
        sim.set_runtime_density_scale(0.0);
        sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor],
                surfaces: vec![WindowSurface::app(win, Rect::new(100, 180, 560, 440), true)],
                cursor: None,
            },
            1.0 / 60.0,
        );
        if let Some(owner) = sim.owners.get_mut(&win) {
            owner.cells.fill(14);
        }
        sim
    };

    let mut slow_sim = setup(0x5100_0001);
    let mut fast_sim = setup(0x5100_0001);
    let init_mass = slow_sim.owner_drift_mass(win);
    assert_eq!(init_mass, fast_sim.owner_drift_mass(win));

    // Slow smooth drag: 2px per 1/30s (60 px/s) across 300px total displacement.
    for step in 1..=150 {
        let left = 100 + step * 2;
        slow_sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor],
                surfaces: vec![WindowSurface::app(
                    win,
                    Rect::new(left, 180, left + 460, 440),
                    true,
                )],
                cursor: None,
            },
            1.0 / 30.0,
        );
        slow_sim.step(1.0 / 30.0);
    }

    // Fast accelerated downward-diagonal flick: 25px per 1/60s (1500 px/s) across 300px total displacement.
    let mut fast_clumps_seen = 0usize;
    for step in 1..=12 {
        let left = 100 + step * 25;
        let top = 180 + step * 10;
        fast_sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor],
                surfaces: vec![WindowSurface::app(
                    win,
                    Rect::new(left, top, left + 460, top + 260),
                    true,
                )],
                cursor: None,
            },
            1.0 / 60.0,
        );
        fast_clumps_seen = fast_clumps_seen.max(fast_sim.frame().clumps.len());
        fast_sim.step(1.0 / 60.0);
    }

    let slow_rem = slow_sim.owner_drift_mass(win);
    let fast_rem = fast_sim.owner_drift_mass(win);
    assert!(
        slow_rem > fast_rem,
        "expected slow smooth drag to retain more snow than fast accelerated flick: slow_rem={slow_rem}, fast_rem={fast_rem}"
    );
    assert!(
        fast_clumps_seen > 0,
        "expected fast accelerated flick to drop falling snow clumps"
    );
}

#[test]
fn multi_way_window_drag_shake_drop_brake_close_and_cursor_interactions() {
    use wf_core::CursorSample;

    let monitor = monitor_1080p();
    let base_rect = Rect::new(200, 180, 620, 420);

    let new_sim = |seed: u64, with_lower: bool| -> Simulation {
        let mut sim = Simulation::with_config(
            seed,
            SimConfig {
                auto_spawn: true,
                flakes_per_megapixel: 0.0,
                min_flakes: 0,
                max_flakes: 0,
                enable_monitor_bottom_fallback: false,
                ..SimConfig::default()
            },
        );
        sim.set_runtime_density_scale(0.0);
        let mut surfaces = vec![WindowSurface::app(WindowId(1), base_rect, true)];
        if with_lower {
            surfaces.push(WindowSurface::app(
                WindowId(2),
                Rect::new(160, 480, 680, 740),
                true,
            ));
        }
        sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor],
                surfaces,
                cursor: None,
            },
            1.0 / 60.0,
        );
        if let Some(owner) = sim.owners.get_mut(&WindowId(1)) {
            owner.cells.fill(16);
            owner.caps.fill(24);
        }
        sim
    };

    // 1. Slow smooth horizontal drag retains >= 90% mass and keeps icicles attached.
    let mut slow_sim = new_sim(0x7001, false);
    for _ in 0..180 {
        slow_sim.step(1.0 / 30.0);
    }
    if let Some(owner) = slow_sim.owners.get_mut(&WindowId(1)) {
        owner.cells.fill(16);
        owner.caps.fill(24);
    }
    let slow_init = slow_sim.owner_drift_mass(WindowId(1));
    let slow_icicles_init = slow_sim.icicle_count();
    assert!(slow_icicles_init > 0);
    for step in 1..=60 {
        let rect = Rect::new(
            base_rect.left + step * 2,
            base_rect.top,
            base_rect.right + step * 2,
            base_rect.bottom,
        );
        slow_sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor],
                surfaces: vec![WindowSurface::app(WindowId(1), rect, true)],
                cursor: None,
            },
            1.0 / 30.0,
        );
        slow_sim.step(1.0 / 30.0);
    }
    let slow_rem = slow_sim.owner_drift_mass(WindowId(1));
    assert!(
        slow_rem * 100 >= slow_init * 90,
        "expected slow smooth drag to retain >= 90% mass: init={slow_init}, rem={slow_rem}"
    );
    assert_eq!(slow_sim.icicle_count(), slow_icicles_init);

    // 2. Fast accelerated diagonal flick sheds more snow than slow drag and spawns clumps.
    let mut flick_sim = new_sim(0x7001, false);
    let mut flick_clumps = 0usize;
    for step in 1..=10 {
        let rect = Rect::new(
            base_rect.left + step * 24,
            base_rect.top + step * 10,
            base_rect.right + step * 24,
            base_rect.bottom + step * 10,
        );
        flick_sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor],
                surfaces: vec![WindowSurface::app(WindowId(1), rect, true)],
                cursor: None,
            },
            1.0 / 60.0,
        );
        flick_clumps = flick_clumps.max(flick_sim.clump_count());
        flick_sim.step(1.0 / 60.0);
    }
    assert!(flick_sim.owner_drift_mass(WindowId(1)) < slow_rem);
    assert!(flick_clumps > 0);

    // 3. Rapid downward pull sheds snow via downward inertia.
    let mut drop_sim = new_sim(0x7002, false);
    let drop_init = drop_sim.owner_drift_mass(WindowId(1));
    let mut drop_clumps = 0usize;
    for step in 1..=8 {
        let rect = Rect::new(
            base_rect.left,
            base_rect.top + step * 22,
            base_rect.right,
            base_rect.bottom + step * 22,
        );
        drop_sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor],
                surfaces: vec![WindowSurface::app(WindowId(1), rect, true)],
                cursor: None,
            },
            1.0 / 60.0,
        );
        drop_clumps = drop_clumps.max(drop_sim.clump_count());
        drop_sim.step(1.0 / 60.0);
    }
    assert!(drop_sim.owner_drift_mass(WindowId(1)) < drop_init);
    assert!(drop_clumps > 0);

    // 4. Brisk horizontal drag followed by sudden stop triggers braking inertial shed.
    let mut brake_sim = new_sim(0x7003, false);
    let mut drag_rect = base_rect;
    for _ in 0..8 {
        drag_rect = Rect::new(
            drag_rect.left + 12,
            drag_rect.top,
            drag_rect.right + 12,
            drag_rect.bottom,
        );
        brake_sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor],
                surfaces: vec![WindowSurface::app(WindowId(1), drag_rect, true)],
                cursor: None,
            },
            1.0 / 60.0,
        );
        brake_sim.step(1.0 / 60.0);
    }
    for _ in 0..16 {
        drag_rect = Rect::new(
            drag_rect.left + 8,
            drag_rect.top,
            drag_rect.right + 8,
            drag_rect.bottom,
        );
        brake_sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor],
                surfaces: vec![WindowSurface::app(WindowId(1), drag_rect, true)],
                cursor: None,
            },
            1.0 / 60.0,
        );
        brake_sim.step(1.0 / 60.0);
    }
    let pre_stop_mass = brake_sim.owner_drift_mass(WindowId(1));
    let pre_stop_clumps = brake_sim.clump_count();
    brake_sim.apply_scene_with_dt(
        Scene {
            monitors: vec![monitor],
            surfaces: vec![WindowSurface::app(WindowId(1), drag_rect, true)],
            cursor: None,
        },
        1.0 / 60.0,
    );
    let post_stop_mass = brake_sim.owner_drift_mass(WindowId(1));
    assert!(
        post_stop_mass < pre_stop_mass || brake_sim.clump_count() > pre_stop_clumps,
        "expected sudden stop after brisk drag to shed snow: pre={pre_stop_mass}, post={post_stop_mass}"
    );

    // 5. Vigorous shake sheds snow progressively and snaps icicles into shards.
    let mut shake_sim = new_sim(0x7004, false);
    for _ in 0..180 {
        shake_sim.step(1.0 / 30.0);
    }
    if let Some(owner) = shake_sim.owners.get_mut(&WindowId(1)) {
        owner.cells.fill(16);
        owner.caps.fill(24);
    }
    assert!(shake_sim.icicle_count() > 0);
    let shake_init = shake_sim.owner_drift_mass(WindowId(1));
    let mut shake_shards = false;
    for step in 1..=36 {
        let dx = if step % 2 == 0 { 42 } else { -42 };
        let rect = Rect::new(
            base_rect.left + dx,
            base_rect.top,
            base_rect.right + dx,
            base_rect.bottom,
        );
        shake_sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor],
                surfaces: vec![WindowSurface::app(WindowId(1), rect, true)],
                cursor: None,
            },
            1.0 / 30.0,
        );
        shake_shards |= !shake_sim.frame().shards.is_empty();
        shake_sim.step(1.0 / 30.0);
    }
    assert!(shake_sim.owner_drift_mass(WindowId(1)) < shake_init);
    assert!(shake_shards);

    // 6. Closing upper snow-laden window showers clumps onto the lower window.
    let mut close_sim = new_sim(0x7005, true);
    let lower_before = close_sim.owner_drift_mass(WindowId(2));
    close_sim.apply_scene_with_dt(
        Scene {
            monitors: vec![monitor],
            surfaces: vec![WindowSurface::app(
                WindowId(2),
                Rect::new(160, 480, 680, 740),
                true,
            )],
            cursor: None,
        },
        1.0 / 30.0,
    );
    assert!(close_sim.clump_count() > 0);
    for _ in 0..90 {
        close_sim.step(1.0 / 30.0);
    }
    assert!(close_sim.owner_drift_mass(WindowId(2)) > lower_before);

    // 7. Brisk cursor brush sweeps snow off the window drift and emits spray.
    let mut cursor_sim = new_sim(0x7006, false);
    let cursor_init = cursor_sim.owner_drift_mass(WindowId(1));
    let mut brush_spray = 0usize;
    for step in 0..10 {
        cursor_sim.apply_cursor(
            Some(CursorSample {
                x: 240 + step * 28,
                y: 174,
                active: true,
            }),
            1.0 / 60.0,
        );
        brush_spray = brush_spray.max(cursor_sim.detached_count());
        cursor_sim.step(1.0 / 60.0);
    }
    assert!(cursor_sim.owner_drift_mass(WindowId(1)) < cursor_init);
    assert!(brush_spray > 0);

    // 8. Fast everyday drag (~1440 px/s) sheds fluttering flakes and pellets without wiping out the snowbank.
    let mut fast_drag_sim = new_sim(0x7007, false);
    let mut fast_detached_seen = 0usize;
    let mut fast_clumps_seen = 0usize;
    for step in 1..=15 {
        let rect = Rect::new(
            base_rect.left + step * 24,
            base_rect.top,
            base_rect.right + step * 24,
            base_rect.bottom,
        );
        fast_drag_sim.apply_scene_with_dt(
            Scene {
                monitors: vec![monitor],
                surfaces: vec![WindowSurface::app(WindowId(1), rect, true)],
                cursor: None,
            },
            1.0 / 60.0,
        );
        fast_detached_seen = fast_detached_seen.max(fast_drag_sim.detached_count());
        fast_clumps_seen = fast_clumps_seen.max(fast_drag_sim.clump_count());
        fast_drag_sim.step(1.0 / 60.0);
    }
    let fast_rem = fast_drag_sim.owner_drift_mass(WindowId(1));
    assert!(
        fast_rem > 0,
        "expected fast everyday drag (~1440 px/s) to preserve remaining snowbank instead of wiping out"
    );
    assert!(
        fast_rem < slow_rem,
        "expected fast everyday drag to shed more snow than slow smooth drag: fast_rem={fast_rem}, slow_rem={slow_rem}"
    );
    assert!(
        fast_detached_seen > 0 && fast_clumps_seen > 0,
        "expected both fluttering detached flakes and falling pellets during fast drag: detached={fast_detached_seen}, clumps={fast_clumps_seen}"
    );
}

#[test]
fn organic_column_cap_has_full_phase_precision_and_pillow_overflow_spreads_laterally() {
    let mut caps = Vec::new();
    let owner = WindowId(0xDEAD_BEEF_CAFE_BABE);
    for col in 0..160 {
        caps.push(organic_column_cap(
            owner,
            SurfaceKind::AppWindow,
            col,
            320,
            24,
            1.0,
            0.2,
        ));
    }
    let min_cap = caps.iter().copied().min().unwrap_or(0);
    let max_cap = caps.iter().copied().max().unwrap_or(0);
    assert!(min_cap >= 19, "expected plush cushion floor, got {min_cap}");
    assert!(
        max_cap > min_cap,
        "expected smooth wave variation across window width"
    );

    // Full center columns redistribute overflow laterally into neighboring open columns.
    let mut pile = OwnerPile {
        kind: SurfaceKind::AppWindow,
        rect: Rect::new(100, 100, 300, 300),
        anchor_left: 100,
        anchor_top: 100,
        moving: false,
        cells: vec![0; 200],
        caps: vec![24; 200],
        jitter_stash: Vec::new(),
    };
    for (offset, cell) in pile.cells[90..=110].iter_mut().enumerate() {
        let idx = 90 + offset;
        *cell = organic_column_cap(WindowId(7), SurfaceKind::AppWindow, idx, 200, 24, 1.0, 0.0);
    }
    let outer_before = pile.cells[72..88]
        .iter()
        .map(|&h| u32::from(h))
        .sum::<u32>()
        + pile.cells[113..129]
            .iter()
            .map(|&h| u32::from(h))
            .sum::<u32>();
    assert_eq!(outer_before, 0);

    deposit_live_snow_pillow_scaled(&mut pile, WindowId(7), 200, 1.0, 0.0);
    let outer_after = pile.cells[72..88]
        .iter()
        .map(|&h| u32::from(h))
        .sum::<u32>()
        + pile.cells[113..129]
            .iter()
            .map(|&h| u32::from(h))
            .sum::<u32>();
    assert!(
        outer_after > 0,
        "expected overflow from full center footprint to spread laterally into adjacent room"
    );
}
