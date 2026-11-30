use sms_types::SenderKind;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

pub fn bank_for_entity(entity: &str) -> Option<&'static str> {
    static BANKS: OnceLock<HashMap<String, String>> = OnceLock::new();
    let banks = BANKS.get_or_init(|| {
        let groups: HashMap<String, Vec<String>> =
            serde_json::from_str(include_str!("../../../src/engine/bankSenders.json"))
                .expect("valid bundled bank sender aliases");
        groups
            .into_iter()
            .flat_map(|(bank, entities)| {
                entities
                    .into_iter()
                    .map(move |entity| (entity, bank.clone()))
            })
            .collect()
    });
    banks.get(&entity.to_ascii_uppercase()).map(String::as_str)
}

pub fn account_bank(sender: &str) -> String {
    let entity = match crate::dlt::parse_sender(sender, false) {
        SenderKind::DltHeader { entity, .. } => entity,
        _ => sms_types::js::trim(sender).to_uppercase(),
    };
    bank_for_entity(&entity)
        .map(str::to_owned)
        .unwrap_or(entity)
}

pub fn canonical_account_digits<'a>(
    digits: Option<&'a str>,
    known: Option<&'a HashSet<String>>,
) -> Option<&'a str> {
    let Some(known) = known else { return digits };
    let Some(digits) = digits else {
        let mut candidates = known
            .iter()
            .filter_map(|value| canonical_account_digits(Some(value), Some(known)));
        let first = candidates.next()?;
        return candidates.all(|other| other == first).then_some(first);
    };
    if digits.len() != 3 {
        return Some(digits);
    }
    let mut matches = known
        .iter()
        .filter(|value| value.len() == 4 && value.ends_with(digits));
    let first = matches.next();
    if matches.next().is_none()
        && let Some(first) = first
    {
        return Some(first);
    }
    Some(digits)
}
