use engine_domain::{Action, SpanId, Step, Story, StoryStep, TraceId};
use std::collections::HashMap;

pub fn build_story(action: &Action, steps: &[Step]) -> Story {
    let index_by_id: HashMap<(TraceId, SpanId), usize> = steps
        .iter()
        .enumerate()
        .map(|(index, step)| ((step.trace_id.clone(), step.id.clone()), index))
        .collect();
    let mut children = vec![Vec::new(); steps.len()];
    let mut roots = Vec::new();

    for (index, step) in steps.iter().enumerate() {
        let parent = step
            .parent_id
            .as_ref()
            .and_then(|parent| index_by_id.get(&(step.trace_id.clone(), parent.clone())))
            .copied()
            .filter(|parent| *parent != index);
        match parent {
            Some(parent) => children[parent].push(index),
            None => roots.push(index),
        }
    }

    sort_indices(&mut roots, steps);
    for child_list in &mut children {
        sort_indices(child_list, steps);
    }

    let mut visited = vec![false; steps.len()];
    let mut ordered = Vec::with_capacity(steps.len());
    for index in roots {
        visit(index, 0, &children, &mut visited, &mut ordered);
    }

    if ordered.len() < steps.len() {
        let mut remaining: Vec<usize> = (0..steps.len()).filter(|index| !visited[*index]).collect();
        sort_indices(&mut remaining, steps);
        for index in remaining {
            visit(index, 0, &children, &mut visited, &mut ordered);
        }
    }

    let story_steps = ordered
        .into_iter()
        .map(|(index, depth)| {
            let step = steps[index].clone();
            StoryStep {
                title: step.name.clone(),
                step,
                depth,
            }
        })
        .collect();

    Story {
        action: action.clone(),
        steps: story_steps,
    }
}

fn sort_indices(indices: &mut [usize], steps: &[Step]) {
    indices.sort_by(|left, right| {
        let left = &steps[*left];
        let right = &steps[*right];
        left.started_at_ms
            .cmp(&right.started_at_ms)
            .then_with(|| left.id.0.cmp(&right.id.0))
    });
}

fn visit(
    index: usize,
    depth: u32,
    children: &[Vec<usize>],
    visited: &mut [bool],
    ordered: &mut Vec<(usize, u32)>,
) {
    if visited[index] {
        return;
    }
    visited[index] = true;
    ordered.push((index, depth));
    for &child in &children[index] {
        visit(child, depth.saturating_add(1), children, visited, ordered);
    }
}
