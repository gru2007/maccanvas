// Apple Screen Sharing session selection, after iShareScreen's SessionSelect
// notes (AGPL-3.0-or-later) and verified against macOS 27 screensharingd.
//
// When the account that authenticated is not the account using the Mac's
// console, screensharingd appends a 76-byte prompt to ServerInit and waits for
// the viewer's choice before it accepts any other message. Apple's Screen
// Sharing app shows this as "Ask to share the screen" / "Log in as yourself".
use aes::cipher::{BlockEncrypt, KeyInit};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{Error, Result};

/// `u16 length = 74 || u16 version = 1`: the first four prompt bytes.
pub(super) const MAGIC: [u8; 4] = [0x00, 0x4a, 0x00, 0x01];
pub(super) const PROMPT_SIZE: usize = 76;
/// The longest acknowledgement accepted from the Mac (observed: 82 bytes).
pub(super) const MAXIMUM_ACK: usize = 4096;

const SHARE_SCREEN: u8 = 0;
const OWN_SESSION: u8 = 2;

fn failed(message: &str) -> Error {
    Error::Protocol(format!("Apple HEVC: {message}"))
}

/// What to do when someone else is signed in to the Mac's screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionChoice {
    /// Log in to this account's own (virtual) desktop. No prompt on the Mac;
    /// the other user's session keeps running untouched. Apple's
    /// "Log in as yourself".
    #[default]
    OwnSession,
    /// Ask the signed-in user to share their screen; they must click Allow.
    ShareScreen,
}

impl SessionChoice {
    pub const ALL: [Self; 2] = [Self::OwnSession, Self::ShareScreen];

    pub fn from_index(index: i32) -> Result<Self> {
        usize::try_from(index)
            .ok()
            .and_then(|index| Self::ALL.get(index).copied())
            .ok_or_else(|| Error::Configuration("Choose a supported Mac session option".into()))
    }

    pub fn index(self) -> i32 {
        Self::ALL
            .iter()
            .position(|&choice| choice == self)
            .expect("session choice is listed") as i32
    }

    fn command(self) -> u8 {
        match self {
            Self::OwnSession => OWN_SESSION,
            Self::ShareScreen => SHARE_SCREEN,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Prompt {
    /// Bit `n` set: command `n` is offered (0 share, 1 reserved, 2 own session).
    pub flags: u32,
    pub console_user: String,
}

impl Prompt {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != PROMPT_SIZE || bytes[..4] != MAGIC {
            return None;
        }
        let flags = u32::from_be_bytes(bytes[4..8].try_into().expect("fixed prompt"));
        let name = &bytes[12..];
        let end = name
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(name.len());
        Some(Self {
            flags,
            console_user: String::from_utf8_lossy(&name[..end]).into_owned(),
        })
    }

    fn offers(&self, command: u8) -> bool {
        self.flags >> command & 1 == 1
    }

    /// The command to send: the preferred one, else whichever the Mac offers.
    pub fn select(&self, preferred: SessionChoice) -> Result<SessionChoice> {
        let alternative = match preferred {
            SessionChoice::OwnSession => SessionChoice::ShareScreen,
            SessionChoice::ShareScreen => SessionChoice::OwnSession,
        };
        [preferred, alternative]
            .into_iter()
            .find(|choice| self.offers(choice.command()))
            .ok_or_else(|| failed("the Mac offers no supported session choice for this account"))
    }
}

/// Builds the length-prefixed reply. The own-session reply carries the
/// account name and password AES-128-ECB encrypted under the RSA1 session key,
/// exactly like the authentication envelope; nothing is sent in clear text.
pub(super) fn reply(
    choice: SessionChoice,
    prompt: &Prompt,
    username: &str,
    password: &str,
    key: &[u8; 16],
) -> Result<Zeroizing<Vec<u8>>> {
    let mut body = Zeroizing::new(Vec::new());
    body.extend_from_slice(&2_u16.to_be_bytes());
    body.extend_from_slice(&[0, 0, 0, 0, choice.command(), 0]);
    match choice {
        SessionChoice::ShareScreen => {
            let user = prompt.console_user.as_bytes();
            if user.len() > 62 {
                return Err(failed("the Mac reported an invalid console account"));
            }
            body.extend_from_slice(user);
            body.resize(72, 0);
        }
        SessionChoice::OwnSession => {
            let (username, password) = (username.as_bytes(), password.as_bytes());
            if username.len() > 63 || password.len() > 63 {
                return Err(Error::Configuration(
                    "Mac account names and passwords must be at most 63 bytes for HEVC".into(),
                ));
            }
            body.resize(0x48, 0);
            let mut secret = Zeroizing::new([0_u8; 128]);
            secret[..username.len()].copy_from_slice(username);
            secret[64..64 + password.len()].copy_from_slice(password);
            let cipher = aes::Aes128::new(key.into());
            for block in secret.as_chunks_mut::<16>().0 {
                cipher.encrypt_block(block.into());
            }
            body.extend_from_slice(&*secret);
        }
    }
    let mut wire = Zeroizing::new(Vec::with_capacity(body.len() + 2));
    wire.extend_from_slice(&(body.len() as u16).to_be_bytes());
    wire.extend_from_slice(&body);
    Ok(wire)
}

#[cfg(test)]
mod tests {
    use aes::cipher::BlockDecrypt;

    use super::*;

    /// The exact prompt macOS 27.2 sent this client while another account
    /// ("screen") was using the console.
    pub(crate) fn observed_prompt() -> [u8; PROMPT_SIZE] {
        let mut prompt = [0; PROMPT_SIZE];
        prompt[..8].copy_from_slice(&[0x00, 0x4a, 0x00, 0x01, 0, 0, 0, 7]);
        prompt[12..18].copy_from_slice(b"screen");
        prompt
    }

    #[test]
    fn parses_the_prompt_macos_sends_before_viewer_info() {
        let prompt = Prompt::parse(&observed_prompt()).unwrap();
        assert_eq!(prompt.flags, 7);
        assert_eq!(prompt.console_user, "screen");
        // An ordinary pre-encryption framebuffer update is not a prompt.
        let mut update = [0; PROMPT_SIZE];
        update[..4].copy_from_slice(&[0, 0, 0, 1]);
        assert!(Prompt::parse(&update).is_none());
        assert!(Prompt::parse(&observed_prompt()[..75]).is_none());
    }

    #[test]
    fn selection_falls_back_to_an_offered_command() {
        let mut prompt = Prompt::parse(&observed_prompt()).unwrap();
        assert_eq!(
            prompt.select(SessionChoice::ShareScreen).unwrap(),
            SessionChoice::ShareScreen
        );
        prompt.flags = 1;
        assert_eq!(
            prompt.select(SessionChoice::OwnSession).unwrap(),
            SessionChoice::ShareScreen
        );
        prompt.flags = 4;
        assert_eq!(
            prompt.select(SessionChoice::ShareScreen).unwrap(),
            SessionChoice::OwnSession
        );
        prompt.flags = 2;
        assert!(prompt.select(SessionChoice::OwnSession).is_err());
    }

    #[test]
    fn own_session_reply_encrypts_the_account() {
        let prompt = Prompt::parse(&observed_prompt()).unwrap();
        let key = [7; 16];
        let wire = reply(
            SessionChoice::OwnSession,
            &prompt,
            "fixture",
            "FixtureOnly",
            &key,
        )
        .unwrap();
        assert_eq!(wire.len(), 202);
        assert_eq!(&wire[..10], &[0, 200, 0, 2, 0, 0, 0, 0, 2, 0]);
        assert!(wire[10..0x4a].iter().all(|&byte| byte == 0));
        assert!(!wire.windows(7).any(|window| window == b"fixture"));
        let mut secret = wire[0x4a..].to_vec();
        let cipher = aes::Aes128::new((&key).into());
        for block in secret.as_chunks_mut::<16>().0 {
            cipher.decrypt_block(block.into());
        }
        assert_eq!(&secret[..8], b"fixture\0");
        assert_eq!(&secret[64..76], b"FixtureOnly\0");
    }

    #[test]
    fn share_reply_names_the_console_account() {
        let prompt = Prompt::parse(&observed_prompt()).unwrap();
        let wire = reply(SessionChoice::ShareScreen, &prompt, "a", "b", &[0; 16]).unwrap();
        assert_eq!(wire.len(), 74);
        assert_eq!(&wire[..10], &[0, 72, 0, 2, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&wire[10..17], b"screen\0");
    }

    #[test]
    fn indexes_round_trip() {
        for choice in SessionChoice::ALL {
            assert_eq!(SessionChoice::from_index(choice.index()).unwrap(), choice);
        }
        assert!(SessionChoice::from_index(2).is_err());
    }
}
