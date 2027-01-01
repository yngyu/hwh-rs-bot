use poise::serenity_prelude::{self as serenity, json, UserId};
use regex::Regex;
use songbird::{input::Input, tracks::TrackHandle, Call};
use tokio::sync::{Mutex, OnceCell};
use url::form_urlencoded;

use std::collections::BTreeMap;
use std::env::var;
use std::sync::Arc;

use crate::db::Db;
use crate::{Context, Error};

const MESSAGE_READ_MAX_LENGTH: usize = 1000;
const CONNECTED_MESSAGE: &str = "お待たせ！";
const DEFAULT_SPEAKER_ID: u8 = 8;
const MENTION_PATTERN: &str = r"<@[!&]?\d+>";

pub struct Voice {
    http_client: Arc<reqwest::Client>,
    voicevox_api_url: String,
    subscribing_channel_id: serenity::ChannelId,
    url_pattern: Regex,
    mention_pattern: Regex,
    play_lock: Mutex<()>,
    db: Arc<Db>,
    speakers_info: OnceCell<BTreeMap<u8, String>>,
}

pub fn build_voice(http_client: Arc<reqwest::Client>, db: Arc<Db>) -> Result<Voice, Error> {
    Ok(Voice {
        http_client,
        voicevox_api_url: var("VOICEVOX_API_URL")?,
        subscribing_channel_id: serenity::ChannelId::new(var("SUBSCRIBING_CHANNEL_ID")?.parse()?),
        url_pattern: Regex::new("https?://")?,
        mention_pattern: Regex::new(MENTION_PATTERN)?,
        play_lock: Mutex::new(()),
        db,
        speakers_info: OnceCell::new(),
    })
}

fn strip_mentions(mention_pattern: &Regex, content: &str) -> String {
    mention_pattern.replace_all(content, "").trim().to_owned()
}

impl Voice {
    pub async fn connect_vc(&self, ctx: Context<'_>) -> Result<(), Error> {
        let Some((guild_id, channel_id)) = ctx.guild().map(|guild| {
            let channel_id = guild
                .voice_states
                .get(&ctx.author().id)
                .and_then(|voice_state| voice_state.channel_id);

            (guild.id, channel_id)
        }) else {
            let _ = ctx.reply("This command can only be used in a server").await;

            return Ok(());
        };

        let connect_to = match channel_id {
            Some(channel) => channel,
            None => {
                let _ = ctx.reply("Not in a voice channel").await;

                return Ok(());
            }
        };

        let manager = songbird::get(ctx.serenity_context())
            .await
            .expect("Songbird Voice client placed in at initialisation.")
            .clone();

        let handler_lock = match manager.join(guild_id, connect_to).await {
            Ok(handler_lock) => handler_lock,
            Err(e) => {
                let _ = ctx.reply("Failed to connect to vc").await;
                return Err(e.into());
            }
        };
        let _ = ctx.reply("connected").await;

        self.play_phrase(handler_lock, &ctx.author().id, CONNECTED_MESSAGE)
            .await?;

        Ok(())
    }

    pub async fn disconnect_vc(&self, ctx: Context<'_>) -> Result<(), Error> {
        let Some(guild_id) = ctx.guild_id() else {
            let _ = ctx.reply("This command can only be used in a server").await;

            return Ok(());
        };

        let manager = songbird::get(ctx.serenity_context())
            .await
            .expect("Songbird Voice client placed in at initialisation.")
            .clone();

        if manager.get(guild_id).is_some() {
            if (manager.remove(guild_id).await).is_err() {
                let _ = ctx.reply("Failed to leave vc").await;
            } else {
                let _ = ctx.reply("disconnected").await;
            }
        } else {
            let _ = ctx.reply("Not in a voice channel").await;
        }

        Ok(())
    }

    pub async fn on_message(
        &self,
        ctx: &serenity::Context,
        message: &serenity::Message,
    ) -> Result<(), Error> {
        if message.channel_id != self.subscribing_channel_id {
            return Ok(());
        }

        if message.author.bot || self.url_pattern.is_match(&message.content) {
            return Ok(());
        }

        let content = strip_mentions(&self.mention_pattern, &message.content);
        if content.is_empty() || content.chars().count() > MESSAGE_READ_MAX_LENGTH {
            return Ok(());
        }

        let Some(guild_id) = message.guild_id else {
            return Ok(());
        };

        let manager = songbird::get(ctx)
            .await
            .expect("Songbird Voice client placed in at initialisation.")
            .clone();

        if let Some(handler_lock) = manager.get(guild_id) {
            // in vc
            self.play_phrase(handler_lock, &message.author.id, &content)
                .await?;
        }

        Ok(())
    }

    /// callable when already in vc
    async fn play_phrase(
        &self,
        handler_lock: Arc<Mutex<Call>>,
        user_id: &UserId,
        text: &str,
    ) -> Result<TrackHandle, Error> {
        let _play_guard = self.play_lock.lock().await;

        let speaker_id = self.get_vc(user_id.get()).await?;
        let text = form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>();

        let audio_query_url = format!(
            "{}/audio_query?text={}&speaker={}",
            self.voicevox_api_url, text, speaker_id
        );

        let audio_query = self
            .http_client
            .post(audio_query_url)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;

        let synthesis_url = format!("{}/synthesis?speaker={}", self.voicevox_api_url, speaker_id);
        let audio: Input = self
            .http_client
            .post(synthesis_url)
            .header("Content-Type", "application/json")
            .body(audio_query)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?
            .into();

        let mut handler = handler_lock.lock().await;

        Ok(handler.enqueue_input(audio).await)
    }

    pub async fn show_vc(&self, ctx: Context<'_>) -> Result<(), Error> {
        let user_id = ctx.author().id.get();
        let speaker_id = self.get_vc(user_id).await?;
        let speakers = self.get_vcs().await?;
        let Some(speaker) = speakers.get(&speaker_id) else {
            ctx.reply(format!("Unknown speaker id: {speaker_id}"))
                .await?;
            return Ok(());
        };

        ctx.reply(speaker).await?;

        Ok(())
    }

    async fn get_vc(&self, user_id: u64) -> Result<u8, Error> {
        let speaker_id = match self.db.get_speaker(user_id).await? {
            Some(speaker_id) => speaker_id,
            None => {
                self.db.update_speaker(user_id, DEFAULT_SPEAKER_ID).await?;
                DEFAULT_SPEAKER_ID
            }
        };

        Ok(speaker_id)
    }

    pub async fn set_vc(&self, ctx: Context<'_>, id: u8) -> Result<(), Error> {
        let user_id = ctx.author().id.get();
        let speakers = self.get_vcs().await?;

        match speakers.get(&id) {
            Some(speaker) => {
                self.db.update_speaker(user_id, id).await?;

                ctx.reply(format!("Your speaker has been set as {speaker}"))
                    .await?;
            }
            None => {
                ctx.reply("The id is invalid.").await?;
            }
        }

        Ok(())
    }

    async fn get_vcs(&self) -> Result<&BTreeMap<u8, String>, Error> {
        self.speakers_info
            .get_or_try_init(|| async {
                let speakers_query_url = format!("{}/speakers", self.voicevox_api_url);

                let speakers_str = self
                    .http_client
                    .get(speakers_query_url)
                    .send()
                    .await?
                    .error_for_status()?
                    .text()
                    .await?;

                let speakers: json::Value = json::from_str(&speakers_str)?;
                let speakers = speakers
                    .as_array()
                    .ok_or("failed to parse speakers: expected JSON array")?;

                let mut speakers_info: BTreeMap<u8, String> = BTreeMap::new();

                for speaker in speakers {
                    let name = speaker
                        .get("name")
                        .and_then(|v| v.as_str())
                        .ok_or("failed to parse speaker name")?;

                    let styles = speaker
                        .get("styles")
                        .and_then(|v| v.as_array())
                        .ok_or("failed to parse speaker styles")?;

                    for style in styles {
                        let style_name = style
                            .get("name")
                            .and_then(|v| v.as_str())
                            .ok_or("failed to parse style name")?;
                        let style_id_u64 = style
                            .get("id")
                            .and_then(|v| v.as_u64())
                            .ok_or("failed to parse style id")?;
                        let style_id = u8::try_from(style_id_u64)?;

                        speakers_info
                            .entry(style_id)
                            .or_insert_with(|| format!("{name} - {style_name}"));
                    }
                }

                Ok(speakers_info)
            })
            .await
    }

    async fn vc_autocomplete(&self, partial: &str) -> Result<Vec<(String, u8)>, Error> {
        let speakers = self.get_vcs().await?;

        let options = speakers
            .iter()
            .filter(|(_, info)| info.contains(partial) || partial.is_empty())
            .map(|(id, info)| (info.clone(), *id))
            .take(25)
            .collect();

        Ok(options)
    }
}

/// Connect to the voice channel the user is in
#[poise::command(slash_command, guild_only)]
pub async fn connect_vc(ctx: Context<'_>) -> Result<(), Error> {
    ctx.data().voice.connect_vc(ctx).await
}

/// Disconnect from the voice channel
#[poise::command(slash_command, guild_only)]
pub async fn disconnect_vc(ctx: Context<'_>) -> Result<(), Error> {
    ctx.data().voice.disconnect_vc(ctx).await
}

/// Show vc
#[poise::command(slash_command)]
pub async fn show_vc(ctx: Context<'_>) -> Result<(), Error> {
    ctx.data().voice.show_vc(ctx).await
}

/// Autocomplete handler for the `id` parameter of `set_vc`
async fn vc_autocomplete(ctx: Context<'_>, partial: &str) -> serenity::CreateAutocompleteResponse {
    let choices = ctx
        .data()
        .voice
        .vc_autocomplete(partial)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(name, id)| serenity::AutocompleteChoice::new(name, id as u64))
        .collect();

    serenity::CreateAutocompleteResponse::new().set_choices(choices)
}

/// Set vc
#[poise::command(slash_command)]
pub async fn set_vc(
    ctx: Context<'_>,
    #[description = "id"]
    #[autocomplete = "vc_autocomplete"]
    id: u8,
) -> Result<(), Error> {
    ctx.data().voice.set_vc(ctx, id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mention_regex() -> Regex {
        Regex::new(MENTION_PATTERN).expect("MENTION_PATTERN must be a valid regex")
    }

    #[test]
    fn strip_mentions_removes_user_mention() {
        let re = mention_regex();
        assert_eq!(
            strip_mentions(&re, "<@123456789012345678> こんにちは"),
            "こんにちは"
        );
    }

    #[test]
    fn strip_mentions_removes_nickname_and_role_mentions() {
        let re = mention_regex();
        assert_eq!(
            strip_mentions(&re, "<@!123456789012345678> おはよう"),
            "おはよう"
        );
        assert_eq!(
            strip_mentions(&re, "<@&987654321098765432> お知らせです"),
            "お知らせです"
        );
    }

    #[test]
    fn strip_mentions_removes_multiple_mentions_in_various_positions() {
        let re = mention_regex();
        assert_eq!(
            strip_mentions(
                &re,
                "<@111111111111111111> <@!222222222222222222> テスト <@333333333333333333>"
            ),
            "テスト"
        );
        assert_eq!(
            strip_mentions(&re, "あした<@123456789012345678>よろしく"),
            "あしたよろしく"
        );
    }

    #[test]
    fn strip_mentions_returns_empty_for_mention_only_messages() {
        let re = mention_regex();
        assert_eq!(strip_mentions(&re, "<@123456789012345678>"), "");
        assert_eq!(
            strip_mentions(&re, "  <@123456789012345678> <@!987654321098765432>  "),
            ""
        );
    }

    #[test]
    fn strip_mentions_preserves_normal_text_and_non_mention_at_signs() {
        let re = mention_regex();
        assert_eq!(
            strip_mentions(&re, "普通のメッセージ 12345"),
            "普通のメッセージ 12345"
        );
        assert_eq!(
            strip_mentions(&re, "メールは foo@example.com です"),
            "メールは foo@example.com です"
        );
    }

    #[tokio::test]
    async fn enqueue_input_queues_tracks_sequentially() {
        use songbird::Driver;

        let mut driver = Driver::default();
        let first = driver.enqueue_input(Vec::<u8>::new().into()).await;
        let second = driver.enqueue_input(Vec::<u8>::new().into()).await;

        assert_eq!(driver.queue().len(), 2);
        assert_eq!(
            driver.queue().current().map(|h| h.uuid()),
            Some(first.uuid())
        );
        let queued: Vec<_> = driver
            .queue()
            .current_queue()
            .into_iter()
            .map(|h| h.uuid())
            .collect();
        assert_eq!(queued, vec![first.uuid(), second.uuid()]);

        driver.queue().stop();
    }
}
