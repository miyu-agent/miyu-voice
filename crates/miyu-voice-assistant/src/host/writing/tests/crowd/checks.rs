//! 「挤着来」的检查：AI 在播的时候没有别的文字在写；跑完以后没有一条悄悄丢了、推了两次、还卡着。

use super::world::World;

impl World {
    /// 请写普通的文字的时候，说完了的话都认出来了（那一句先记进会话），认得太慢的（3 秒）不等。
    pub(super) fn check_heard(&mut self, ids: &[String]) {
        let pending = self.recognizing.values().any(|end| self.now < end + 3_000);
        if pending && self.plain.contains(&ids[0]) {
            self.found.push(format!(
                "{}: asked for {ids:?} while {:?} were still being recognized",
                self.now, self.recognizing
            ));
        }
    }

    /// AI 在播的时候，核心在写的请来的文字只能是播着的那一轮自己的（让出场以后接着写的不算）。
    pub(super) fn check_overlap(&mut self) {
        let (Some((id, round)), Some(turn)) = (self.playing, &self.core.running) else {
            return;
        };
        if !turn.request.invited_text() || turn.yielded {
            return;
        }
        let seqs = self.rounds.get(&round).map(|(_, seqs)| seqs.as_slice());
        let own = seqs
            .unwrap_or_default()
            .iter()
            .any(|seq| turn.request.texts.contains(seq));
        if !own {
            let problem = format!(
                "sentence {id} of round {round} ({seqs:?}) was playing while job {} ({:?}) was being written",
                turn.request.job, turn.request.to
            );
            if self.found.last() != Some(&problem) {
                self.found.push(problem);
            }
        }
    }

    /// 场控和宿主里一条文字、一个单位都不剩。
    pub(super) fn empty(&self) -> bool {
        let floor = self.heart.held().floor;
        let units = [
            floor.waiting,
            floor.paid,
            floor.texts,
            floor.owners,
            floor.parked,
        ];
        units == [0; 5] && self.writing.unfinished() == 0
    }

    /// 跑完以后：没有一条悄悄丢了、推了两次、还卡着。
    pub(super) fn problems(&mut self) -> Vec<String> {
        let mut found = std::mem::take(&mut self.found);
        for seq in &self.accepted {
            let times = self.dropped.get(seq).map_or(0, |(_, times)| *times);
            let said = self.said.contains(seq);
            if times > 1 {
                found.push(format!("{seq} dropped {times} times"));
            }
            if times == 0 && !said && !self.cut.contains(seq) {
                found.push(format!("{seq} was neither said nor dropped"));
            }
        }
        found.extend(self.speech_problems());
        if !self.empty() {
            let floor = self.heart.held().floor;
            let units = self.writing.unfinished();
            found.push(format!("stuck: {units} units in the host, {floor:?}"));
        }
        found
    }
}
