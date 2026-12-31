//! Convierte el scroll horizontal en cambios de Espacio. Puro.

use std::time::{Duration, Instant};

use gpui::TouchPhase;

/// Recorrido que cuenta como un cambio.
pub const THRESHOLD: f32 = 50.;
/// Recorrido a partir del cual se sabe si el gesto es horizontal o vertical.
const DECIDE: f32 = 8.;
/// Cuánto más horizontal que vertical debe ser, para no confundirlo con un scroll torcido.
const SLOPE: f32 = 1.5;
/// Una rueda no avisa de cuándo empieza ni acaba: una pausa así inicia otro gesto.
const IDLE: Duration = Duration::from_millis(200);
/// Con una rueda girando sin parar, tiempo entre un cambio y el siguiente.
const REPEAT: Duration = Duration::from_millis(350);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Next,
    Previous,
}

#[derive(Default)]
pub struct Swipe {
    axis: Option<Axis>,
    x: f32,
    y: f32,
    /// Trackpad: los dedos marcan el principio y el final.
    touching: bool,
    /// Los dedos ya se han levantado: lo que llega es inercia.
    coasting: bool,
    fired: Option<Instant>,
    last: Option<Instant>,
}

impl Swipe {
    /// Procesa un evento. El primer valor indica si es parte de un gesto horizontal, y por tanto
    /// no debe desplazar nada más.
    pub fn scroll(
        &mut self,
        x: f32,
        y: f32,
        phase: TouchPhase,
        now: Instant,
    ) -> (bool, Option<Step>) {
        let idle = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) > IDLE);
        if phase == TouchPhase::Started {
            *self = Self {
                touching: true,
                ..Default::default()
            };
        } else if idle && (!self.touching || self.coasting) {
            *self = Self::default();
        }
        self.last = Some(now);

        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.coasting = true;
        }
        if !self.coasting {
            self.x += x;
            self.y += y;
            if self.axis.is_none() && self.x.abs().max(self.y.abs()) >= DECIDE {
                self.axis = Some(if self.x.abs() > self.y.abs() * SLOPE {
                    Axis::Horizontal
                } else {
                    Axis::Vertical
                });
            }
        }
        if self.axis != Some(Axis::Horizontal) {
            return (false, None);
        }

        let ready = match self.fired {
            None => true,
            Some(_) if self.touching => false,
            Some(fired) => now.saturating_duration_since(fired) >= REPEAT,
        };
        if !ready {
            // Lo que gire la rueda durante la espera no cuenta para el siguiente cambio.
            self.x = 0.;
        }
        if self.coasting || !ready || self.x.abs() < THRESHOLD {
            return (true, None);
        }
        let step = if self.x < 0. {
            Step::Next
        } else {
            Step::Previous
        };
        self.x = 0.;
        self.fired = Some(now);
        (true, Some(step))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reproduce eventos separados 10 ms y devuelve los cambios.
    fn play(swipe: &mut Swipe, start: Instant, events: &[(f32, f32, TouchPhase)]) -> Vec<Step> {
        events
            .iter()
            .enumerate()
            .filter_map(|(index, (x, y, phase))| {
                let now = start + Duration::from_millis(10) * index as u32;
                swipe.scroll(*x, *y, *phase, now).1
            })
            .collect()
    }

    #[test]
    fn one_trackpad_swipe_is_one_step_even_with_momentum() {
        let mut events = vec![(0., 0., TouchPhase::Started)];
        events.extend([(-20., 1., TouchPhase::Moved); 20]);
        events.push((0., 0., TouchPhase::Ended));
        events.extend([(-30., 0., TouchPhase::Moved); 60]);
        let (mut swipe, start) = (Swipe::default(), Instant::now());
        assert_eq!(play(&mut swipe, start, &events), [Step::Next]);

        // Otro deslizamiento cuenta aunque interrumpa la inercia del anterior.
        let back = [
            (0., 0., TouchPhase::Started),
            (30., 0., TouchPhase::Moved),
            (30., 0., TouchPhase::Moved),
        ];
        let later = start + Duration::from_millis(850);
        assert_eq!(play(&mut swipe, later, &back), [Step::Previous]);
    }

    #[test]
    fn vertical_and_slanted_scrolls_are_left_alone() {
        for (x, y) in [(0., -30.), (-20., -30.), (-25., 20.)] {
            let mut swipe = Swipe::default();
            swipe.scroll(0., 0., TouchPhase::Started, Instant::now());
            for _ in 0..20 {
                let result = swipe.scroll(x, y, TouchPhase::Moved, Instant::now());
                assert_eq!(result, (false, None));
            }
        }
    }

    #[test]
    fn a_short_nudge_does_nothing() {
        let events = [
            (0., 0., TouchPhase::Started),
            (-30., 0., TouchPhase::Moved),
            (0., 0., TouchPhase::Ended),
        ];
        assert_eq!(play(&mut Swipe::default(), Instant::now(), &events), []);
    }

    #[test]
    fn a_side_wheel_steps_once_per_notch_with_a_pause() {
        let (mut swipe, start) = (Swipe::default(), Instant::now());
        let notch = [(-THRESHOLD, 0., TouchPhase::Moved)];
        assert_eq!(play(&mut swipe, start, &notch), [Step::Next]);
        let later = start + Duration::from_millis(400);
        assert_eq!(play(&mut swipe, later, &notch), [Step::Next]);
        // Girándola sin parar durante 800 ms: al principio y cada 350 ms.
        let later = start + Duration::from_secs(2);
        let spin = [(-THRESHOLD, 0., TouchPhase::Moved); 80];
        assert_eq!(play(&mut swipe, later, &spin).len(), 3);
    }
}
