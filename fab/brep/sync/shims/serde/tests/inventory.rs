use makepad_solidsync_serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(from = "u32", into = "u32")]
pub struct Revision {
    #[serde(rename = "serial")]
    pub number: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Edit {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<Revision>,
    },
}

#[test]
fn serde_derives_accept_the_inventory_and_nothing_else() {
    let Change::Edit { revision } = Change::Edit {
        revision: Some(Revision { number: 7 }),
    };
    assert_eq!(revision.unwrap().number, 7);
}
