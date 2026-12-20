# Motion inspiration: from the X animation list to Engine microinteractions

Date: 2026-12-20. This note records the animation research for the post-0.1
editor/agent work and how the findings were applied to Engine. It is a design
input and implementation record, not an approved release specification.

## Source post

The [X post by Max (@maxinspo) from 2026-12-18](https://x.com/maxinspo/status/2133856551832093171)
lists “14 repos that make your AI agent way better at animation.” The post
body was read with Agent Reach (channel X); the fourteen `t.co` links resolved
to:

1. [flohoeller/affectui](https://github.com/flohoeller/affectui) — React
   components for agent runs, tool calls, traces, handoffs and approvals, with
   motion components and a “no animation library” single-file approach.
2. [remotion-dev/skills](https://github.com/remotion-dev/skills) — Agent Skills
   for authoring Remotion animation projects.
3. [motiondivision/motion](https://github.com/motiondivision/motion) — Motion
   (Framer Motion) for JavaScript and React layout and spring animation.
4. [airbnb/lottie-web](https://github.com/airbnb/lottie-web) — Lottie vector
   animation playback.
5. [juliangarnier/anime](https://github.com/juliangarnier/anime) — Anime.js
   animation engine.
6. [motion-canvas/motion-canvas](https://github.com/motion-canvas/motion-canvas)
   — programmatic motion graphics.
7. [ManimCommunity/manim](https://github.com/ManimCommunity/manim) — mathematical
   animation scenes.
8. [jonobr1/two.js](https://github.com/jonobr1/two.js) — 2D drawing and motion.
9. [konvajs/konva](https://github.com/konvajs/konva) — 2D canvas framework.
10. [CreateJS/TweenJS](https://github.com/CreateJS/TweenJS) — tweening library.
11. [lume/lume](https://github.com/lume/lume) — web 3D/2D rendering.
12. [mattdesl/gifenc](https://github.com/mattdesl/gifenc) — GIF encoding.
13. [jeremyckahn/shifty](https://github.com/jeremyckahn/shifty) — tweening
    engine.
14. [franciscop/ola](https://github.com/franciscop/ola) — number interpolation.

## What is relevant to Engine

Most of the list is production tooling for video, canvas, vector or tweening
work; it does not belong in the shell of a dense developer application. The
useful pattern comes from the first item: affectUI’s agent surfaces communicate
state with small, local, self-contained motion — status changes, tool cards and
approval decisions — rather than a global animation layer. Motion’s layout and
spring model is a reference for easing and interruption behaviour, and the
Remotion skills are a reminder to stage timing deliberately. AffectUI also
demonstrates that a library dependency is not required for this class of
feedback.

Engine therefore uses a small CSS-native motion system with no new runtime
dependency. This keeps the initial Tauri UI bundle at 491 kB, avoids new
packaging/licence surface, and gives WebKitGTK only transform and opacity work.

## Implemented in Engine

The tokens and keyframes live at the end of `ui/src/styles.css`:

- spring brand mark hover: a short rotate/scale and a fading signal ring;
- topbar icon lift and press; sparkle and theme icons have their own small
  rotations, and action buttons share the same timing;
- explorer icon feedback, with a quarter-turn `+`, a rotating refresh icon and
  a lifted terminal icon;
- a sliding active-tab underline and a one-shot icon pop when a code tab becomes
  active;
- quiet panel and terminal-drawer entrances using opacity and a 3–8 px rise;
- agent message/tool-card/approval entrances, a breathing pending approval icon,
  and a shimmering “Agent is working…” label (with a plain-colour fallback when
  background-clip text is unavailable);
- a slow pulse on the editor’s unsaved dot.

The motion is feedback, not decoration that carries meaning on its own: labels,
status text and ARIA state remain present. All transforms are removed by the
explicit `prefers-reduced-motion` block, and the existing global duration
override remains in place; the active-tab underline and status colour changes
still appear without animation. The CSS contract test
(`ui/src/motion.test.ts`) guards the tokens, keyframes and reduced-motion
rules.

## Verification

- UI suite: 32 files / 204 tests at the review-fix build, including the motion
  contract and axe checks; the later final workspace build passes 33 files / 215
  tests (see the [final build notes](../release/2026-12-20-editor-agent-build.md)).
- `npm --prefix ui run lint`: 0 errors, 4 pre-existing warnings;
  `npm --prefix ui run build`: green, main chunk 509.13 kB at the review-fix build
  and 514.43 kB at the final workspace build.
- Real-window brand hover captured in
  [this still](screenshots/2026-12-20-brand-hover-motion.png) and
  [its detail crop](screenshots/2026-12-20-brand-hover-motion-detail.png).
- Reduced motion is covered by the CSS contract and explicit media query; a
  live OS-level reduced-motion toggle was not part of this check.
