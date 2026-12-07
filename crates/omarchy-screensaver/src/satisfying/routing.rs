use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

pub type Point = (i32, i32);

pub struct UnionFind {
    parent: Vec<usize>,
    rank: Vec<usize>,
    pub num_components: usize,
}

impl UnionFind {
    pub fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
            rank: vec![0; n],
            num_components: n,
        }
    }

    pub fn find(&mut self, i: usize) -> usize {
        if self.parent[i] != i {
            let r = self.find(self.parent[i]);
            self.parent[i] = r;
        }
        self.parent[i]
    }

    pub fn union(&mut self, i: usize, j: usize) -> bool {
        let ri = self.find(i);
        let rj = self.find(j);
        if ri == rj {
            return false;
        }
        if self.rank[ri] < self.rank[rj] {
            self.parent[ri] = rj;
        } else if self.rank[ri] > self.rank[rj] {
            self.parent[rj] = ri;
        } else {
            self.parent[rj] = ri;
            self.rank[ri] += 1;
        }
        self.num_components -= 1;
        true
    }

    pub fn connected(&mut self, i: usize, j: usize) -> bool {
        self.find(i) == self.find(j)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct HeapItem {
    f: f64,
    h: f64,
    tie: usize,
    pos: Point,
    dir: Option<(i32, i32)>,
}

impl Eq for HeapItem {}

impl Ord for HeapItem {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f
            .total_cmp(&self.f)
            .then_with(|| other.h.total_cmp(&self.h))
            .then_with(|| other.tie.cmp(&self.tie))
    }
}

impl PartialOrd for HeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn heuristic(a: Point, b: Point) -> f64 {
    ((a.0 - b.0).abs() + (a.1 - b.1).abs()) as f64
}

pub fn a_star_search(
    start: Point,
    goal: Point,
    blocked: &HashSet<Point>,
    reserved: &HashSet<Point>,
    size: i32,
) -> Option<Vec<Point>> {
    if start == goal {
        return Some(vec![start]);
    }
    let dirs = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let bend_penalty = 0.5;
    let mut tie = 0usize;
    let mut open = BinaryHeap::new();
    let h0 = heuristic(start, goal);
    open.push(HeapItem {
        f: h0,
        h: h0,
        tie,
        pos: start,
        dir: None,
    });

    let mut cost_so_far: HashMap<(Point, Option<(i32, i32)>), f64> = HashMap::new();
    cost_so_far.insert((start, None), 0.0);
    let mut came_from: HashMap<(Point, Option<(i32, i32)>), (Point, Option<(i32, i32)>)> =
        HashMap::new();
    let mut best_goal_state = None;

    while let Some(item) = open.pop() {
        if item.pos == goal {
            best_goal_state = Some((item.pos, item.dir));
            break;
        }
        let cur_cost = *cost_so_far
            .get(&(item.pos, item.dir))
            .unwrap_or(&f64::INFINITY);
        for d in dirs {
            let nxt = (item.pos.0 + d.0, item.pos.1 + d.1);
            if !(0..size).contains(&nxt.0) || !(0..size).contains(&nxt.1) {
                continue;
            }
            if blocked.contains(&nxt) {
                continue;
            }
            if nxt != goal && reserved.contains(&nxt) {
                continue;
            }
            let turn_cost = if item.dir.is_some() && item.dir != Some(d) {
                bend_penalty
            } else {
                0.0
            };
            let new_cost = cur_cost + 1.0 + turn_cost;
            let sk = (nxt, Some(d));
            if new_cost < *cost_so_far.get(&sk).unwrap_or(&f64::INFINITY) {
                cost_so_far.insert(sk, new_cost);
                let h = heuristic(nxt, goal);
                tie += 1;
                open.push(HeapItem {
                    f: new_cost + h,
                    h,
                    tie,
                    pos: nxt,
                    dir: Some(d),
                });
                came_from.insert(sk, (item.pos, item.dir));
            }
        }
    }

    let mut cur = best_goal_state?;
    let mut path = vec![cur.0];
    while let Some(&prev) = came_from.get(&cur) {
        cur = prev;
        path.push(cur.0);
    }
    path.reverse();
    Some(path)
}

pub struct RoutePath {
    pub points: Vec<Point>,
    pub distance: usize,
    pub reveal_start: f64,
    pub reveal_end: f64,
}

pub struct PlannedRoutes {
    pub nodes: Vec<Point>,
    pub blocked: Vec<Point>,
    pub paths: Vec<RoutePath>,
    pub connected: bool,
    pub total_distance: usize,
}

pub fn plan_routes(seed: u64, node_count: usize, obstacle_density: f64, size: i32) -> PlannedRoutes {
    let mut rng = StdRng::seed_from_u64(seed);
    let mut blocked_set = HashSet::new();
    let total_cells = (size * size) as usize;
    let target_obstacles = (total_cells as f64 * obstacle_density.clamp(0.0, 0.8)) as usize;
    let num_clusters = (target_obstacles / 16).max(1);
    for _ in 0..num_clusters {
        if blocked_set.len() >= target_obstacles {
            break;
        }
        let cw = rng.gen_range(2..=4);
        let ch = rng.gen_range(2..=4);
        let cx = rng.gen_range(1..=(size - cw - 1).max(1));
        let cy = rng.gen_range(1..=(size - ch - 1).max(1));
        for ox in cx..cx + cw {
            for oy in cy..cy + ch {
                if blocked_set.len() < target_obstacles {
                    blocked_set.insert((ox, oy));
                }
            }
        }
    }
    while blocked_set.len() < target_obstacles {
        blocked_set.insert((rng.gen_range(0..size), rng.gen_range(0..size)));
    }

    let mut available = Vec::new();
    for x in 2..(size - 2) {
        for y in 2..(size - 2) {
            if !blocked_set.contains(&(x, y)) {
                available.push((x, y));
            }
        }
    }
    available.shuffle(&mut rng);

    let mut nodes: Vec<Point> = Vec::new();
    for &cell in &available {
        if nodes.len() >= node_count {
            break;
        }
        if nodes
            .iter()
            .all(|n| (cell.0 - n.0).abs() + (cell.1 - n.1).abs() >= 3)
        {
            nodes.push(cell);
        }
    }
    if nodes.len() < node_count {
        for &cell in &available {
            if nodes.len() >= node_count {
                break;
            }
            if !nodes.contains(&cell) {
                nodes.push(cell);
            }
        }
    }

    let num_nodes = nodes.len();
    let mut blocked_sorted: Vec<Point> = blocked_set.iter().copied().collect();
    blocked_sorted.sort_unstable();
    if num_nodes == 0 {
        return PlannedRoutes {
            nodes: Vec::new(),
            blocked: blocked_sorted,
            paths: Vec::new(),
            connected: true,
            total_distance: 0,
        };
    }

    let mut uf = UnionFind::new(num_nodes);
    let node_set: HashSet<Point> = nodes.iter().copied().collect();
    let mut candidate_edges = Vec::new();
    for i in 0..num_nodes {
        for j in (i + 1)..num_nodes {
            let d = (nodes[i].0 - nodes[j].0).abs() + (nodes[i].1 - nodes[j].1).abs();
            candidate_edges.push((d, i, j));
        }
    }
    candidate_edges.sort_unstable();

    let mut reserved_cells = HashSet::new();
    let mut paths_data = Vec::new();
    let mut cumulative_distance = 0usize;

    for &(_, u, v) in &candidate_edges {
        if uf.connected(u, v) {
            continue;
        }
        let mut impassable = reserved_cells.clone();
        for &pt in &node_set {
            if pt != nodes[u] && pt != nodes[v] {
                impassable.insert(pt);
            }
        }
        if let Some(path) = a_star_search(nodes[u], nodes[v], &blocked_set, &impassable, size)
            && path.len() >= 2
        {
            uf.union(u, v);
            for &pt in &path[1..path.len() - 1] {
                reserved_cells.insert(pt);
            }
            let dist = path.len() - 1;
            let rs = cumulative_distance as f64;
            let re = (cumulative_distance + dist) as f64;
            cumulative_distance += dist;
            paths_data.push(RoutePath {
                points: path,
                distance: dist,
                reveal_start: rs,
                reveal_end: re,
            });
        }
    }

    let connected = uf.num_components <= 1;
    PlannedRoutes {
        nodes,
        blocked: blocked_sorted,
        paths: paths_data,
        connected,
        total_distance: cumulative_distance,
    }
}
