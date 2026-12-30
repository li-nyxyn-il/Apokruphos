//! Checks on dialogue trees, topics, conditions and actions.

use super::*;
use crate::favor::{beyond_book, grave_act_in, CHOSEN, FORSAKEN};
use crate::library::text_book;
use crate::mythos::MAX_TALE_SIZE;

/// Checks a dialogue tree and reports the first problem found. `sprites` are
/// the person's pictures, `place_sites` the keys of the sites in their
/// place, and `factions` the factions the world has.
pub fn check_tree(
    tree: &DialogueTree,
    sprites: &[Sprite],
    place_sites: &[String],
    factions: &[FactionId],
) -> Result<(), TreeProblem> {
    if tree.entries.is_empty() {
        return Err(TreeProblem::NoEntries);
    }
    for (i, node) in tree.nodes.iter().enumerate() {
        check_speaker(node)?;
        if tree.nodes[..i].iter().any(|n| n.key == node.key) {
            return Err(TreeProblem::DuplicateNode(node.key.clone()));
        }
        if node.key.contains('/')
            || node.key == crate::quest::BACK
            || node.key == crate::caravan::CARAVANS_NODE
            || node.key == crate::interpret::POINTING
        {
            return Err(TreeProblem::ReservedNodeKey(node.key.clone()));
        }
    }
    let leads_to = tree.entries.iter().map(|e| Some(&e.node)).chain(
        tree.nodes
            .iter()
            .flat_map(|n| n.choices.iter().map(|c| c.next.as_ref())),
    );
    // `<back>` returns to a hub, and `quest/node` is a quest's node, which
    // the quest's loader checks.
    for target in leads_to
        .flatten()
        .filter(|t| t.as_str() != crate::quest::BACK && !t.contains('/'))
    {
        if tree.node(target).is_none() {
            return Err(TreeProblem::MissingNode(target.clone()));
        }
    }
    for entry in &tree.entries {
        check_condition(&entry.when, place_sites, factions)?;
    }
    for node in &tree.nodes {
        if let Some(name) = &node.sprite {
            if !sprites.iter().any(|s| &s.name == name) {
                return Err(TreeProblem::UnknownSprite(name.clone()));
            }
        }
        for choice in &node.choices {
            check_condition(&choice.when, place_sites, factions)?;
            for action in &choice.actions {
                check_action(action, factions)?;
            }
        }
    }
    Ok(())
}

/// Only a fireside talk has more than one speaker.
pub(crate) fn check_speaker(node: &crate::dialogue::Node) -> Result<(), TreeProblem> {
    match &node.by {
        Some(_) => Err(TreeProblem::SpeaksForAnother(node.key.clone())),
        None => Ok(()),
    }
}

/// Checks a list of topics: keys, conditions, actions, flags, and that
/// each leads to a node of `nodes` (the person's tree, or the quest's nodes
/// for them), to `<back>`, to a quest node, or to the end.
pub fn check_topics(
    topics: &[Topic],
    nodes: &[crate::dialogue::Node],
    place_sites: &[String],
    factions: &[FactionId],
) -> Result<(), TreeProblem> {
    for (i, topic) in topics.iter().enumerate() {
        if topic.key.trim().is_empty() {
            return Err(TreeProblem::Blank("a topic's key"));
        }
        if topic.key.contains('/') {
            return Err(TreeProblem::ReservedNodeKey(topic.key.clone()));
        }
        if topics[..i].iter().any(|t| t.key == topic.key) {
            return Err(TreeProblem::DuplicateTopic(topic.key.clone()));
        }
        if let Some(flag) = &topic.while_flag {
            check_flag(flag)?;
        }
        check_choice(&topic.choice, place_sites, factions)?;
        if topic.at == crate::dialogue::TopicPlace::Opening {
            for action in &topic.choice.actions {
                check_unasked_action(action, factions)?;
            }
        }
        if let Some(next) = &topic.choice.next {
            let known = next == crate::quest::BACK
                || next.contains('/')
                || nodes.iter().any(|n| &n.key == next);
            if !known {
                return Err(TreeProblem::MissingNode(next.clone()));
            }
        }
    }
    Ok(())
}

/// Checks a choice's condition and actions.
pub(crate) fn check_choice(
    choice: &crate::dialogue::Choice,
    place_sites: &[String],
    factions: &[FactionId],
) -> Result<(), TreeProblem> {
    check_condition(&choice.when, place_sites, factions)?;
    for action in &choice.actions {
        check_action(action, factions)?;
    }
    Ok(())
}

pub(super) fn check_flag(flag: &str) -> Result<(), TreeProblem> {
    if flag.trim().is_empty() {
        Err(TreeProblem::BlankFlag)
    } else {
        Ok(())
    }
}

fn known_text(key: &str) -> Result<(), TreeProblem> {
    match text_book().text(key) {
        Some(_) => Ok(()),
        None => Err(TreeProblem::UnknownText(key.to_string())),
    }
}

/// Reports a reveal that the game would refuse.
pub(super) fn check_knowledge(knowledge: &Knowledge) -> Result<(), TreeProblem> {
    knowledge
        .check()
        .map_err(|error| TreeProblem::BadKnowledge(error.to_string()))
}

/// [`check_action`] for an action that runs without the player choosing it,
/// where nothing could warn them of a grave act.
pub(crate) fn check_unasked_action(
    action: &Action,
    factions: &[FactionId],
) -> Result<(), TreeProblem> {
    if let Some(key) = grave_act_in(std::slice::from_ref(action)) {
        return Err(TreeProblem::UnwarnedGraveAct(key.to_string()));
    }
    check_action(action, factions)
}

/// Reports an action that would fail every time it is picked. Quest,
/// person and topic keys are checked only for being blank here; the quest
/// loader checks that they exist.
pub(crate) fn check_action(action: &Action, factions: &[FactionId]) -> Result<(), TreeProblem> {
    let blank = |text: &str, what: &'static str| {
        if text.trim().is_empty() {
            Err(TreeProblem::Blank(what))
        } else {
            Ok(())
        }
    };
    match action {
        Action::StartQuest(quest) | Action::RevealQuest(quest) | Action::FailQuest(quest) => {
            blank(quest, "a quest's key")
        }
        Action::SetQuestStage { quest, stage } => {
            blank(quest, "a quest's key")?;
            blank(stage, "a stage's key")
        }
        Action::Signal { quest, name } => {
            blank(quest, "a quest's key")?;
            blank(name, "a signal's name")
        }
        Action::AddTopic { person, topic } | Action::RemoveTopic { person, topic } => {
            if let Some(person) = person {
                blank(person, "a person's key")?;
            }
            blank(topic, "a topic's key")
        }
        Action::JoinFaction { faction, .. } | Action::LeaveFaction(faction)
            if !factions.contains(faction) =>
        {
            Err(TreeProblem::UnknownFaction(faction.key().to_string()))
        }
        Action::JoinFaction { .. } | Action::LeaveFaction(_) => Ok(()),
        Action::ChangeHostility { from, .. } if !factions.contains(from) => {
            Err(TreeProblem::UnknownFaction(from.key().to_string()))
        }
        Action::ChangeHostility { toward, .. } if !factions.contains(toward) => {
            Err(TreeProblem::UnknownFaction(toward.key().to_string()))
        }
        Action::GraveAct(key) => match beyond_book().grave_act(key) {
            Some(_) => Ok(()),
            None => Err(TreeProblem::UnknownGraveAct(key.clone())),
        },
        Action::Insight(key) => match beyond_book().insight(key) {
            Some(_) => Ok(()),
            None => Err(TreeProblem::UnknownInsight(key.clone())),
        },
        Action::FindText(key) => known_text(key),
        Action::StartTale { size, .. } if !(1..=MAX_TALE_SIZE).contains(size) => {
            Err(TreeProblem::BadTaleSize(*size))
        }
        Action::StartTale { key, text, at, .. } => {
            blank(key, "a tale's key")?;
            blank(text, "a tale's words")?;
            at.as_ref().map_or(Ok(()), |at| blank(at, "a place's key"))
        }
        Action::SetFlag(flag) | Action::ClearFlag(flag) => check_flag(flag),
        Action::WriteJournal(text) if text.trim().is_empty() => Err(TreeProblem::BlankJournal),
        Action::WriteJournal(_) => Ok(()),
        Action::ChangeHostility { from, toward, .. } if from == toward => {
            Err(TreeProblem::HostilityTowardItself(from.clone()))
        }
        Action::ChangeHostility { .. } => Ok(()),
        Action::GiveItem { item, .. } | Action::TakeItem { item, .. } if item.trim().is_empty() => {
            Err(TreeProblem::BlankItemName)
        }
        Action::GiveItem { .. } | Action::TakeItem { .. } => Ok(()),
        Action::GrantItem(item) => item
            .check_pack()
            .map_err(|error| TreeProblem::BadGrantedItem(error.to_string())),
        Action::Reveal(knowledge) => check_knowledge(knowledge),
        Action::Unmark(key) => blank(key, "a mark's key"),
        Action::AssignRole { faction, .. }
        | Action::RemoveRole { faction, .. }
        | Action::PardonCrimes(faction)
            if !factions.contains(faction) =>
        {
            Err(TreeProblem::UnknownFaction(faction.key().to_string()))
        }
        Action::WaitUntil { hour } if *hour >= HOURS_PER_DAY => Err(TreeProblem::BadHour(*hour)),
        Action::RecordCrime { kind } if kind.trim().is_empty() => Err(TreeProblem::BlankCrimeKind),
        Action::AssignRole { .. }
        | Action::RemoveRole { .. }
        | Action::PardonCrimes(_)
        | Action::RecordCrime { .. } => Ok(()),
        Action::ChangeAttitude(_)
        | Action::SetAttitude(_)
        | Action::Recruit
        | Action::Dismiss
        | Action::SetReason { .. }
        | Action::SendOut(_)
        | Action::GoOnAlone { .. }
        | Action::GoHome { .. }
        | Action::TeachLitany
        | Action::Show(_)
        | Action::FindTeaching(_)
        | Action::ScholarTask(_)
        | Action::ShowWares
        | Action::LiftHaunt
        | Action::JoinCaravan { .. }
        | Action::WaitUntil { .. }
        | Action::WoundPlayer(_)
        | Action::SetRecruitable(_)
        | Action::Pay { .. }
        | Action::RepayDebt
        | Action::AnswerToLaw { .. }
        | Action::GiveUpCaptive { .. }
        | Action::SellCaptive { .. }
        | Action::BuyBack { .. }
        | Action::StartCombat => Ok(()),
    }
}

/// Walks a condition and everything nested inside it.
pub(crate) fn check_condition(
    condition: &Condition,
    place_sites: &[String],
    factions: &[FactionId],
) -> Result<(), TreeProblem> {
    let blank = |text: &str, what: &'static str| {
        if text.trim().is_empty() {
            Err(TreeProblem::Blank(what))
        } else {
            Ok(())
        }
    };
    match condition {
        Condition::QuestRunning(quest) | Condition::QuestEnded { quest, .. } => {
            blank(quest, "a quest's key")
        }
        Condition::QuestAt { quest, stage } | Condition::QuestVisited { quest, stage } => {
            blank(quest, "a quest's key")?;
            blank(stage, "a stage's key")
        }
        Condition::ObjectiveDone { quest, objective } => {
            blank(quest, "a quest's key")?;
            blank(objective, "an objective's key")
        }
        Condition::HasTopic(topic) => blank(topic, "a topic's key"),
        Condition::Favor { at_least, .. } if !(FORSAKEN..=CHOSEN).contains(at_least) => {
            Err(TreeProblem::BadStanding(*at_least))
        }
        Condition::Favor { .. } | Condition::Adheres(_) => Ok(()),
        Condition::HoldsText(key) => known_text(key),
        Condition::TalkTold(key) => blank(key, "a talk's key"),
        Condition::HeardTale(key) => blank(key, "a tale's key"),
        Condition::Interpreted { by: Some(person) } => blank(person, "a person's key"),
        Condition::PersonDead(person) => blank(person, "a person's key"),
        Condition::About { person, cond } => {
            blank(person, "a person's key")?;
            // The other person's place is not known here, so a site test
            // inside cannot be checked against it.
            check_condition(cond, &[], factions).or_else(|problem| match problem {
                TreeProblem::UnknownSite(_) => Ok(()),
                problem => Err(problem),
            })
        }
        Condition::PlayerInFaction(faction) if !factions.contains(faction) => {
            Err(TreeProblem::UnknownFaction(faction.key().to_string()))
        }
        Condition::PlayerInFaction(_) => Ok(()),
        Condition::All(inner) | Condition::Any(inner) => inner
            .iter()
            .try_for_each(|c| check_condition(c, place_sites, factions)),
        Condition::Not(inner) => check_condition(inner, place_sites, factions),
        Condition::FactionHostility { from, toward, .. } => {
            match [from, toward].into_iter().find(|f| !factions.contains(f)) {
                Some(unknown) => Err(TreeProblem::UnknownFaction(unknown.key().to_string())),
                None => Ok(()),
            }
        }
        Condition::IsFactionHead(faction)
        | Condition::HasRole { faction, .. }
        | Condition::IsWithin(faction)
        | Condition::FactionActive(faction)
        | Condition::OpenCrimes { faction, .. }
            if !factions.contains(faction) =>
        {
            Err(TreeProblem::UnknownFaction(faction.key().to_string()))
        }
        Condition::Flag(flag) => check_flag(flag),
        Condition::HourBetween { from, to } => {
            match [*from, *to].into_iter().find(|h| *h >= HOURS_PER_DAY) {
                Some(hour) => Err(TreeProblem::BadHour(hour)),
                None => Ok(()),
            }
        }
        Condition::PartyAtSite(key) if !place_sites.contains(key) => {
            Err(TreeProblem::UnknownSite(key.clone()))
        }
        Condition::Knows(knowledge) => check_knowledge(knowledge),
        Condition::Camp(setting) => setting
            .place()
            .map_or(Ok(()), |place| blank(place, "a place's key")),
        Condition::PartyAtSite(_)
        | Condition::Always
        | Condition::Attitude(_)
        | Condition::Hostility(_)
        | Condition::Friendliness(_)
        | Condition::Bucket(_)
        | Condition::IsFactionHead(_)
        | Condition::HasRole { .. }
        | Condition::IsWithin(_)
        | Condition::FactionActive(_)
        | Condition::OpenCrimes { .. }
        | Condition::IsFollower
        | Condition::InParty
        | Condition::Recruitable
        | Condition::Dismissed
        | Condition::PlayerHas { .. }
        | Condition::NpcHas { .. }
        | Condition::CanPay { .. }
        | Condition::Tongue(_)
        | Condition::Mythos(_)
        | Condition::KnownFor(_)
        | Condition::Interpreted { by: None }
        | Condition::AkstadaUp(_) => Ok(()),
    }
}

/// The keys of nodes that no entry and no choice leads to, in tree order.
/// The editor warns about these. They are not an error.
pub fn unreachable_nodes(tree: &DialogueTree) -> Vec<String> {
    let mut reached: BTreeSet<&str> = BTreeSet::new();
    let mut pending: Vec<&str> = tree.entries.iter().map(|e| e.node.as_str()).collect();
    while let Some(key) = pending.pop() {
        if !reached.insert(key) {
            continue;
        }
        if let Some(node) = tree.node(key) {
            pending.extend(node.choices.iter().filter_map(|c| c.next.as_deref()));
        }
    }
    tree.nodes
        .iter()
        .filter(|n| !reached.contains(n.key.as_str()))
        .map(|n| n.key.clone())
        .collect()
}
