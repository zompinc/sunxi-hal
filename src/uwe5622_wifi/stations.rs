//! Commands about joined stations: keys, Block Ack answers and
//! disconnects (docs/uwe5622-protocol.md sections 11.7 and 11.10).

use super::protocol::{CIPHER_CCMP, command, key_op};
use super::{Error, Wifi};

impl Wifi {
    /// Answers the last ADDBA request (see docs/uwe5622-protocol.md
    /// section 11.10), if one is waiting: accepts or rejects it. It is
    /// recorded even when it arrives while a command waits for its reply.
    /// A host that accepts should reorder frames that arrive with the
    /// `ba_session` flag.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn answer_addba(&mut self, ctx: u8, accept: bool) -> Result<(), Error> {
        let Some((tid, lut)) = self.link.addba.take() else {
            return Ok(());
        };
        let Some(mac) = self.station_mac(lut) else {
            return Ok(());
        };
        let mut answer = [0u8; 9];
        answer[0] = 1;
        answer[1] = tid;
        answer[2..8].copy_from_slice(&mac);
        answer[8] = u8::from(accept);
        let mut reply = [0u8; 16];
        self.exchange(ctx, command::BA, &answer, &mut reply, None)
            .await?;
        Ok(())
    }

    /// `KEY` add: installs CCMP key `key` at `index` on interface `ctx`,
    /// as the pairwise key of station `mac`, or as the group key when
    /// `mac` is `None` (docs/uwe5622-protocol.md section 11.7.1). The
    /// receive counter starts at 0.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn add_key(
        &mut self,
        ctx: u8,
        index: u8,
        mac: Option<[u8; 6]>,
        key: &[u8; 16],
    ) -> Result<(), Error> {
        let mut payload = [0u8; 27 + 16];
        payload[0] = key_op::ADD;
        payload[1] = index;
        payload[2] = u8::from(mac.is_some());
        payload[3..9].copy_from_slice(&mac.unwrap_or([0; 6]));
        payload[25] = CIPHER_CCMP;
        payload[26] = 16;
        payload[27..].copy_from_slice(key);
        let mut reply = [0u8; 16];
        self.exchange(ctx, command::KEY, &payload, &mut reply, None)
            .await?;
        Ok(())
    }

    /// `KEY` set default: makes the key at `index` the one for group
    /// frames.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn set_default_key(&mut self, ctx: u8, index: u8) -> Result<(), Error> {
        let mut reply = [0u8; 16];
        self.exchange(
            ctx,
            command::KEY,
            &[key_op::SET_DEFAULT, index],
            &mut reply,
            None,
        )
        .await?;
        Ok(())
    }

    /// `KEY` delete: removes the key at `index`, the pairwise key of
    /// station `mac` or the group key when `mac` is `None`.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn delete_key(
        &mut self,
        ctx: u8,
        index: u8,
        mac: Option<[u8; 6]>,
    ) -> Result<(), Error> {
        let mut payload = [0u8; 9];
        payload[0] = key_op::DELETE;
        payload[1] = index;
        payload[2] = u8::from(mac.is_some());
        payload[3..9].copy_from_slice(&mac.unwrap_or([0; 6]));
        let mut reply = [0u8; 16];
        self.exchange(ctx, command::KEY, &payload, &mut reply, None)
            .await?;
        Ok(())
    }

    /// `DEL_STATION`: disconnects station `mac` with 802.11 reason code
    /// `reason`; the firmware sends the Deauthentication frame.
    ///
    /// # Errors
    ///
    /// See [`Wifi::command`].
    pub async fn del_station(&mut self, ctx: u8, mac: [u8; 6], reason: u16) -> Result<(), Error> {
        let mut payload = [0u8; 8];
        payload[..6].copy_from_slice(&mac);
        payload[6..].copy_from_slice(&reason.to_le_bytes());
        let mut reply = [0u8; 16];
        self.exchange(ctx, command::DEL_STATION, &payload, &mut reply, None)
            .await?;
        Ok(())
    }
}
