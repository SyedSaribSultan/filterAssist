//! Grouping faces into people. Pure arithmetic on face vectors: no model and no database here.
use std::collections::{HashMap, HashSet};

/// One detected face. `vec` has length 1, so a dot product of two faces is how alike they are (1 = same).
#[derive(Clone, Debug)]
pub struct FaceVec {
    pub id: i64,
    /// The picture or video frame it was found in. Two faces in one shot are two different people.
    pub shot: (i64, u32),
    pub person: Option<i64>,
    pub vec: Vec<f32>,
}

/// How alike two faces must be. Both values belong to the face model that made the vectors.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// A new face joins a person at or above this.
    pub join: f32,
    /// Two groups become one person at or above this.
    pub merge: f32,
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 { a.iter().zip(b).map(|(x, y)| x * y).sum() }

struct Group { id: i64, sum: Vec<f32>, norm: f32, members: Vec<usize>, shots: HashSet<(i64, u32)>, touched: bool }

impl Group {
    fn new(id: i64, size: usize) -> Self { Group { id, sum: vec![0.0; size], norm: 0.0, members: vec![], shots: HashSet::new(), touched: false } }
    fn add(&mut self, index: usize, face: &FaceVec) {
        for (s, v) in self.sum.iter_mut().zip(&face.vec) { *s += v; }
        self.norm = dot(&self.sum, &self.sum).sqrt().max(f32::MIN_POSITIVE);
        self.members.push(index);
        self.shots.insert(face.shot);
    }
    /// How alike a face is to the average face of this group.
    fn near(&self, v: &[f32]) -> f32 { dot(&self.sum, v) / self.norm }
}

/// How alike a face is to a group: the mean of its three best matches among the members.
/// One lucky match cannot pull a stranger in, and one odd picture cannot keep a friend out.
fn closeness(face: &FaceVec, group: &Group, faces: &[FaceVec]) -> f32 {
    let mut best = [f32::MIN; 3];
    for &m in &group.members {
        let s = dot(&face.vec, &faces[m].vec);
        if s > best[2] { best[2] = s; best.sort_by(|a, b| b.total_cmp(a)); }
    }
    let n = group.members.len().min(3);
    best[..n].iter().sum::<f32>() / n as f32
}

/// Give every face without a person a person, then join groups that are the same person.
/// A face that already has a person keeps it, so what the owner saw yesterday is still true today:
/// the only change to old faces is two people becoming one. `named` people are never joined to each other.
/// New people get ids counting up from `next_id`. Returns the joins as (gone, kept).
pub fn group(faces: &mut [FaceVec], named: &HashSet<i64>, limits: Limits, mut next_id: i64) -> Vec<(i64, i64)> {
    let Some(size) = faces.first().map(|f| f.vec.len()) else { return vec![] };
    let mut groups: Vec<Group> = vec![];
    let mut at: HashMap<i64, usize> = HashMap::new();
    for i in 0..faces.len() {
        if let Some(p) = faces[i].person {
            let g = *at.entry(p).or_insert_with(|| { groups.push(Group::new(p, size)); groups.len() - 1 });
            groups[g].add(i, &faces[i]);
        }
    }
    for i in 0..faces.len() {
        if faces[i].person.is_some() { continue; }
        let face = &faces[i];
        // The average face is a fast first look; only the four nearest groups get the careful comparison.
        let mut near: Vec<(f32, usize)> = groups.iter().enumerate().filter(|(_, g)| !g.shots.contains(&face.shot)).map(|(gi, g)| (g.near(&face.vec), gi)).collect();
        near.sort_by(|a, b| b.0.total_cmp(&a.0));
        let best = near.iter().take(4).map(|&(_, gi)| (closeness(face, &groups[gi], faces), gi)).max_by(|a, b| a.0.total_cmp(&b.0));
        let g = match best {
            Some((s, gi)) if s >= limits.join => gi,
            _ => { groups.push(Group::new(next_id, size)); next_id += 1; groups.len() - 1 }
        };
        groups[g].add(i, &faces[i]);
        groups[g].touched = true;
        faces[i].person = Some(groups[g].id);
    }

    // Join groups, most alike first. Only groups this run changed are looked at, so a later run is quick.
    let mut pairs: Vec<(f32, usize, usize)> = vec![];
    for a in 0..groups.len() {
        for b in a + 1..groups.len() {
            if !groups[a].touched && !groups[b].touched { continue; }
            let s = dot(&groups[a].sum, &groups[b].sum) / (groups[a].norm * groups[b].norm);
            if s >= limits.merge { pairs.push((s, a, b)); }
        }
    }
    pairs.sort_by(|x, y| y.0.total_cmp(&x.0));
    let mut now: Vec<usize> = (0..groups.len()).collect();
    let mut joins = vec![];
    for (_, a, b) in pairs {
        let (a, b) = (now[a], now[b]);
        if a == b { continue; }
        let (ga, gb) = (&groups[a], &groups[b]);
        if named.contains(&ga.id) && named.contains(&gb.id) { continue; }
        if !ga.shots.is_disjoint(&gb.shots) { continue; }
        // Earlier joins moved the averages, so look again before joining these two.
        if dot(&ga.sum, &gb.sum) / (ga.norm * gb.norm) < limits.merge { continue; }
        // A person with a name survives; otherwise the older one does.
        let keep_a = if named.contains(&ga.id) != named.contains(&gb.id) { named.contains(&ga.id) } else { ga.id < gb.id };
        let (keep, gone) = if keep_a { (a, b) } else { (b, a) };
        let members = std::mem::take(&mut groups[gone].members);
        for m in members {
            let face = faces[m].clone();
            groups[keep].add(m, &face);
            faces[m].person = Some(groups[keep].id);
        }
        for slot in now.iter_mut() { if *slot == gone { *slot = keep; } }
        joins.push((groups[gone].id, groups[keep].id));
    }
    joins
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits { join: 0.5, merge: 0.6 };

    /// A face of person `who` (a direction of its own), bent a little by `wobble`.
    fn face(id: i64, shot: i64, who: usize, wobble: f32) -> FaceVec {
        let mut v = vec![0.0f32; 8];
        v[who] = 1.0;
        v[(who + 1 + id as usize % 3) % 8] += wobble;
        let n = dot(&v, &v).sqrt();
        FaceVec { id, shot: (shot, 0), person: None, vec: v.iter().map(|x| x / n).collect() }
    }
    fn people(faces: &[FaceVec]) -> Vec<i64> { faces.iter().map(|f| f.person.unwrap()).collect() }

    #[test]
    fn the_same_face_in_different_pictures_is_one_person() {
        let mut faces = vec![face(1, 1, 0, 0.1), face(2, 2, 0, 0.2), face(3, 3, 4, 0.1), face(4, 4, 0, 0.3), face(5, 5, 4, 0.2)];
        group(&mut faces, &HashSet::new(), LIMITS, 1);
        let p = people(&faces);
        assert_eq!((p[0], p[1], p[3]), (p[0], p[0], p[0]));
        assert_eq!(p[2], p[4]);
        assert_ne!(p[0], p[2]);
    }

    #[test]
    fn two_faces_in_one_picture_are_never_one_person() {
        let mut faces = vec![face(1, 1, 0, 0.0), face(2, 1, 0, 0.05)];
        group(&mut faces, &HashSet::new(), LIMITS, 1);
        let p = people(&faces);
        assert_ne!(p[0], p[1]);
    }

    #[test]
    fn a_later_run_keeps_the_people_it_already_made() {
        let mut faces = vec![face(1, 1, 0, 0.1), face(2, 2, 4, 0.1)];
        group(&mut faces, &HashSet::new(), LIMITS, 1);
        let before = people(&faces);
        faces.push(face(3, 3, 4, 0.2));
        faces.push(face(4, 4, 6, 0.1));
        let joins = group(&mut faces, &HashSet::new(), LIMITS, 3);
        let after = people(&faces);
        assert!(joins.is_empty());
        assert_eq!(&after[..2], &before[..]);
        assert_eq!(after[2], before[1]);
        assert_eq!(after[3], 3);
    }

    #[test]
    fn groups_that_are_one_person_join_and_the_named_one_survives() {
        let mut faces = vec![face(1, 1, 0, 0.1), face(2, 2, 0, 0.2), face(3, 3, 0, 0.3)];
        faces[0].person = Some(1);
        faces[1].person = Some(2);
        let joins = group(&mut faces, &HashSet::from([2]), LIMITS, 3);
        assert_eq!(joins, vec![(1, 2)]);
        assert_eq!(people(&faces), vec![2, 2, 2]);
    }

    #[test]
    fn two_named_people_are_never_joined() {
        let mut faces = vec![face(1, 1, 0, 0.1), face(2, 2, 0, 0.2), face(3, 3, 0, 0.3)];
        faces[0].person = Some(1);
        faces[1].person = Some(2);
        let joins = group(&mut faces, &HashSet::from([1, 2]), LIMITS, 3);
        assert!(joins.is_empty());
        assert_ne!(faces[0].person, faces[1].person);
    }
}
