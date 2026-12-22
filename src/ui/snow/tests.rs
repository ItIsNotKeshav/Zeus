use super::scene::*;
use super::*;

const FRAME: f32 = 1.0 / 60.0;

fn place() -> Place {
    Place {
        width: 900.0,
        height: 700.0,
        left: 50.0,
        top: 640.0,
        field: 800.0,
        radius: 24.0,
    }
}

fn scene() -> Scene {
    let mut scene = Scene::new();
    scene.settle_on(place());
    scene
}

fn run(scene: &mut Scene, seconds: f32, falling: bool) {
    for _ in 0..(seconds / FRAME) as usize {
        scene.step(FRAME, falling);
    }
}

/// Drags what is in hand along the ground from `from` to `to`.
fn drag(scene: &mut Scene, from: (f32, f32), to: (f32, f32)) {
    for step in 0..=60 {
        let t = step as f32 / 60.0;
        let x = from.0 + (to.0 - from.0) * t;
        let y = from.1 + (to.1 - from.1) * t;
        scene.drag(x, y, FRAME);
        scene.step(FRAME, false);
    }
    // The hand stops before it lets go.
    for _ in 0..30 {
        scene.drag(to.0, to.1, FRAME);
        scene.step(FRAME, false);
    }
}

fn roll(scene: &mut Scene, from: f32, to: f32) -> u32 {
    assert!(scene.grab(from, 3.0));
    drag(scene, (from, 3.0), (to, 3.0));
    let id = scene.holding().expect("the ball stays in hand");
    scene.release();
    id
}

fn depth(scene: &Scene) -> f32 {
    scene.drift.iter().sum()
}

/// The point of it all for performance: once no more snow comes in, the last
/// flake lands and the scene has nothing left to draw a frame for.
#[test]
fn a_scene_left_alone_comes_to_rest() {
    let mut scene = scene();
    scene.place_snowman(300.0);
    run(&mut scene, 30.0, true);
    assert!(scene.moving());
    assert!(
        (4..=16).contains(&scene.flakes.len()),
        "{}",
        scene.flakes.len()
    );
    run(&mut scene, 40.0, false);
    assert_eq!(Pace::of(&scene, false), Pace::Still);
    assert!(scene.flakes.is_empty() && scene.bits.is_empty());
}

/// The snow keeps to a strip over the composer, also when a snowman's wave
/// brings a flurry in: the chat above it stays clear.
#[test]
fn snow_falls_only_just_above_the_composer() {
    let mut scene = scene();
    let place = place();
    for round in 0..40 {
        if round == 20 {
            scene.gust();
        }
        run(&mut scene, 0.5, true);
        assert!(!scene.flakes.is_empty());
        for flake in &scene.flakes {
            let seen = scene.shows(flake) > 0.0;
            assert!(!seen || flake.y >= place.top - SKY, "{flake:?}");
            assert!(flake.y <= place.top + place.radius, "{flake:?}");
        }
    }
}

#[test]
fn snow_piles_up_to_a_limit_and_thins_over_the_rounded_ends() {
    let mut scene = scene();
    let before = depth(&scene);
    run(&mut scene, 240.0, true);
    assert!(depth(&scene) > before);
    assert!(scene.drift.iter().all(|depth| *depth <= DEPTH + 0.01));
    assert!(scene.drift[0] < 0.1 && *scene.drift.last().unwrap() < 0.1);
}

#[test]
fn a_ball_rolled_through_the_snow_grows_and_leaves_a_track() {
    let mut scene = scene();
    let before = depth(&scene);
    roll(&mut scene, 120.0, 420.0);
    run(&mut scene, 2.0, false);
    let ball = &scene.bodies[0];
    assert!(ball.reach() > 9.0, "{}", ball.reach());
    assert!(ball.reach() <= BALL_MAX);
    assert!(ball.turn > 5.0, "it rolled: {}", ball.turn);
    assert!(depth(&scene) < before * 0.8);
    assert!(scene.ground(260.0) < 1.5, "the track is bare");
    assert!(!scene.moving());
}

#[test]
fn a_press_that_rolls_nothing_leaves_no_ball_behind() {
    let mut scene = scene();
    assert!(scene.grab(300.0, 3.0));
    assert_eq!(Pace::of(&scene, true), Pace::Every);
    scene.step(FRAME, false);
    scene.release();
    assert!(scene.bodies.is_empty());
    // Bare field has no snow to take.
    scene.drift.fill(0.0);
    assert!(!scene.grab(300.0, 3.0));
}

#[test]
fn three_balls_stacked_make_a_snowman_whatever_order_they_come_in() {
    let mut scene = scene();
    for (from, to) in [(100.0, 250.0), (720.0, 420.0), (300.0, 380.0)] {
        // Fresh snow for each.
        run(&mut scene, 200.0, true);
        run(&mut scene, 40.0, false);
        let id = roll(&mut scene, from, to);
        run(&mut scene, 1.0, false);
        if scene.bodies.len() == 1 {
            continue;
        }
        let (x, y) = scene
            .bodies
            .iter()
            .find(|body| body.id == id)
            .map(|body| (body.x, body.y + body.reach()))
            .unwrap();
        let (over, top) = scene
            .bodies
            .iter()
            .find(|body| body.id != id)
            .map(|body| (body.x, body.y + body.height()))
            .unwrap();
        assert!(scene.grab(x, y));
        assert_eq!(scene.holding(), Some(id));
        drag(&mut scene, (x, y), (x, y + 90.0));
        drag(&mut scene, (x, y + 90.0), (over, y + 90.0));
        drag(&mut scene, (over, y + 90.0), (over, top + 14.0));
        scene.release();
        run(&mut scene, 2.0, false);
    }
    assert_eq!(scene.bodies.len(), 1);
    let snowman = &scene.bodies[0];
    assert!(snowman.is_snowman(), "{:?}", snowman.balls);
    assert!(
        snowman.balls.windows(2).all(|pair| pair[1] < pair[0]),
        "{:?}",
        snowman.balls
    );
    assert!(!scene.moving());
}

#[test]
fn a_hard_throw_bursts_and_gives_the_snow_back() {
    let mut scene = scene();
    roll(&mut scene, 120.0, 420.0);
    run(&mut scene, 1.0, false);
    let before = depth(&scene);
    let ball = scene.bodies[0].clone();
    let at = (ball.x, ball.y + ball.reach());
    assert!(scene.grab(at.0, at.1));
    for step in 0..14 {
        scene.drag(at.0, at.1 + step as f32 * 18.0, FRAME);
        scene.step(FRAME, false);
    }
    scene.release();
    run(&mut scene, 4.0, false);
    assert!(scene.bodies.is_empty());
    assert!(depth(&scene) > before);
    assert!(!scene.moving());
}

#[test]
fn the_composer_holds_only_a_few_and_a_resize_keeps_them_on_it() {
    let mut scene = scene();
    for _ in 0..12 {
        run(&mut scene, 60.0, true);
        roll(&mut scene, 200.0, 500.0);
    }
    assert!(scene.bodies.len() <= 5);
    scene.settle_on(Place {
        field: 300.0,
        width: 400.0,
        ..place()
    });
    run(&mut scene, 5.0, false);
    for body in &scene.bodies {
        assert!((0.0..=300.0).contains(&body.x), "{}", body.x);
    }
}

#[test]
fn fireworks_burst_and_burn_out() {
    let mut scene = scene();
    scene.fireworks(12, 7.0);
    let mut most = 0;
    for _ in 0..(12.0 / FRAME) as usize {
        scene.step(FRAME, false);
        most = most.max(scene.bits.len());
    }
    assert!((60..=320).contains(&most), "{most}");
    assert!(!scene.moving());
}
