# Dictation

A voice build of the Togle desktop types what you say into the text field with the cursor. On Windows that field can belong to any app. On [macOS](macos.md) and [Linux](linux.md) it is a field in the Togle window. The [keys](../README.md#keys) table shows how to start and stop. You can change the keys under **Settings → Keyboard shortcuts**.

## Speech recognition

Togle recognizes speech on your computer by default, and the sound stays there. It uses Parakeet TDT 0.6B v3 for 25 European languages. Whisper checks passages that Parakeet is unsure of and hears the other languages.

Togle downloads the speech program and the models only after you press **Download** under **Settings → Voice & meetings** or on the page of a meeting. The button names the size. Togle checks each file against a fixed checksum before it uses it. There are builds for Windows, Linux and macOS on x64 and ARM64. An installed released Togle uses the same folder, so its files count too.

| System | Folder |
| --- | --- |
| Windows | `%LOCALAPPDATA%\togle\speech` |
| macOS | `~/Library/Application Support/togle/speech` |
| Linux | `${XDG_DATA_HOME:-~/.local/share}/togle/speech` |

Set `TOGLE_SPEECH_HOME` to use another folder.

With a connected OpenAI key you can choose OpenAI under **Settings → Voice & meetings → Speech is heard**. Then the sound goes to OpenAI and that key pays for it.

**Clean up what I say** is on by default. The AI model that you connected for Geni gets the words without the sound. It adds punctuation, drops filler words and follows corrections that you make while you speak. If it takes longer than eight seconds or no model is connected, Togle types what it heard.

## Names and terms

**Settings → Voice & meetings → Names and terms** holds up to 100 words with the spelling that you want. Add a “heard as” form to a word that Togle keeps getting wrong. **Snippets** below it holds up to 50 longer texts. Say the phrase of a snippet, such as “my work email”, and Togle inserts the saved text. **Try sample text** shows what your words and snippets do to a text, without a microphone.

## Recent dictations

Your last ten dictations stay in the tray menu under **Copy a recent dictation** until Togle closes. To keep more, turn on **Keep recent dictations** under **Settings → Voice & meetings**. Togle then keeps the last 50 for seven days, encrypted on this computer. You can copy each one there or clear them all.

## How words reach a field on Windows

1. When you start to speak, Togle notes the field with the cursor, its text and its selection.
2. Before it types, it reads the field again. If the cursor or the text changed, it types nothing and keeps the words ready to copy.
3. It copies the words, sends one Ctrl+V and puts the earlier clipboard back in all its formats. If you copied something meanwhile, your copy stays. Togle keeps its own words out of the clipboard history and the cloud clipboard.
4. It checks that the words arrived. If it cannot tell, it says so and never tries a second time.

Some fields get other treatment.

- **Terminals.** The words go in as one typed line. Line breaks and tabs become spaces. Togle never presses Enter.
- **Windows of an administrator.** Windows drops keys that Togle sends there. The words go to the clipboard and you paste them.
- **Passwords, read-only and disabled fields.** Togle types nothing there.
- **A clipboard that Togle cannot save.** One line is typed instead. Longer text stays ready to copy.
- **Pictures.** A picture that you took with Show goes in first and the words follow. A terminal gets its path in quotes.

One dictation can last two minutes and hold 16,000 characters.

## Checks

The rules above have tests in [field.rs](../native/terminal/src/voice/field.rs), [typist.rs](../native/terminal/src/voice/typist.rs) and the [Windows modules](../native/terminal/src/voice/windows/). Run them on Windows from `native/`.

```sh
cargo test --locked -p togle-native-terminal --features voice voice::
```

They use made-up fields and windows of their own. Single apps such as editors, browsers and remote desktops still need a check by a person.
