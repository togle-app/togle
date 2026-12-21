use anyhow::{Context, Result, anyhow, ensure};
use jni::objects::{JByteArray, JObject, JValue};
use jni::{JNIEnv, JavaVM};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::PathBuf;
use zeroize::Zeroizing;

const PROVIDER: &str = "AndroidKeyStore";
const ALIAS: &str = "app.togle.native.dev.device-store-v1";
const MAX: usize = 256 * 1024;

#[derive(Clone, Copy)]
pub enum Record {
    Account,
    Membership,
    Drafts,
    PictureDrafts,
}

impl Record {
    fn name(self) -> &'static str {
        match self {
            Self::Account => "studio-account",
            Self::Membership => "paired-membership",
            Self::Drafts => "chat-drafts",
            Self::PictureDrafts => "chat-picture-drafts",
        }
    }

    fn limit(self) -> usize {
        match self {
            Self::PictureDrafts => 12 * 1024 * 1024,
            _ => MAX,
        }
    }
}

pub struct Vault(PathBuf);

impl Vault {
    pub fn new(root: PathBuf) -> Self {
        Self(root)
    }

    pub fn read(&self, record: Record) -> Result<Option<Zeroizing<String>>> {
        let file = match File::open(self.0.join(record.name())) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        let limit = record.limit();
        file.take((limit + 29) as u64).read_to_end(&mut bytes)?;
        ensure!(
            (28..=limit + 28).contains(&bytes.len()),
            "The saved device data is invalid"
        );
        let (nonce, ciphertext) = bytes.split_at(12);
        let plaintext = self.cipher(record, ciphertext, Some(nonce))?;
        Ok(Some(Zeroizing::new(String::from_utf8(plaintext)?)))
    }

    pub fn save(&self, record: Record, text: &str) -> Result<()> {
        ensure!(text.len() <= record.limit(), "The device data is too large");
        let sealed = self.cipher(record, text.as_bytes(), None)?;
        fs::create_dir_all(&self.0)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.0)?;
        file.write_all(&sealed)?;
        file.as_file().sync_all()?;
        file.persist(self.0.join(record.name()))?;
        Ok(())
    }

    fn cipher(&self, record: Record, input: &[u8], nonce: Option<&[u8]>) -> Result<Vec<u8>> {
        // Android initializes this VM handle before opening the app window.
        let vm = unsafe { JavaVM::from_raw(ndk_context::android_context().vm().cast()) }?;
        let mut env = vm.attach_current_thread()?;
        let create = nonce.is_none()
            && !self.0.join(Record::Account.name()).try_exists()?
            && !self.0.join(Record::Drafts.name()).try_exists()?
            && !self.0.join(Record::PictureDrafts.name()).try_exists()?
            && !self.0.join(Record::Membership.name()).try_exists()?;
        let result = env.with_local_frame(32, |env| transform(env, input, record, nonce, create));
        if env.exception_check()? {
            env.exception_clear()?;
            return Err(anyhow!(
                "Android could not open the device's encrypted storage"
            ));
        }
        result
    }
}

fn transform(
    env: &mut JNIEnv<'_>,
    input: &[u8],
    record: Record,
    nonce: Option<&[u8]>,
    create: bool,
) -> Result<Vec<u8>> {
    let key = get_key(env, create)?;
    let algorithm = env.new_string("AES/GCM/NoPadding")?;
    let cipher = env
        .call_static_method(
            "javax/crypto/Cipher",
            "getInstance",
            "(Ljava/lang/String;)Ljavax/crypto/Cipher;",
            &[JValue::Object(&algorithm)],
        )?
        .l()?;
    if let Some(nonce) = nonce {
        let iv = env.byte_array_from_slice(nonce)?;
        let spec = env.new_object(
            "javax/crypto/spec/GCMParameterSpec",
            "(I[B)V",
            &[JValue::Int(128), JValue::Object(&iv)],
        )?;
        env.call_method(
            &cipher,
            "init",
            "(ILjava/security/Key;Ljava/security/spec/AlgorithmParameterSpec;)V",
            &[JValue::Int(2), JValue::Object(&key), JValue::Object(&spec)],
        )?;
    } else {
        env.call_method(
            &cipher,
            "init",
            "(ILjava/security/Key;)V",
            &[JValue::Int(1), JValue::Object(&key)],
        )?;
    }
    let purpose = env.byte_array_from_slice(record.name().as_bytes())?;
    env.call_method(&cipher, "updateAAD", "([B)V", &[JValue::Object(&purpose)])?;
    let bytes = env.byte_array_from_slice(input)?;
    let result = env
        .call_method(&cipher, "doFinal", "([B)[B", &[JValue::Object(&bytes)])?
        .l()?;
    let result = env.convert_byte_array(JByteArray::from(result))?;
    if nonce.is_some() {
        return Ok(result);
    }
    let iv = env.call_method(&cipher, "getIV", "()[B", &[])?.l()?;
    let mut data = env.convert_byte_array(JByteArray::from(iv))?;
    ensure!(
        data.len() == 12,
        "The Android keystore returned an unexpected data format"
    );
    data.extend(result);
    Ok(data)
}

fn get_key<'local>(env: &mut JNIEnv<'local>, create: bool) -> Result<JObject<'local>> {
    let provider = env.new_string(PROVIDER)?;
    let alias = env.new_string(ALIAS)?;
    let store = env
        .call_static_method(
            "java/security/KeyStore",
            "getInstance",
            "(Ljava/lang/String;)Ljava/security/KeyStore;",
            &[JValue::Object(&provider)],
        )?
        .l()?;
    let null = JObject::null();
    env.call_method(
        &store,
        "load",
        "(Ljava/security/KeyStore$LoadStoreParameter;)V",
        &[JValue::Object(&null)],
    )?;
    let key = env
        .call_method(
            &store,
            "getKey",
            "(Ljava/lang/String;[C)Ljava/security/Key;",
            &[JValue::Object(&alias), JValue::Object(&null)],
        )?
        .l()?;
    if !key.is_null() {
        return Ok(key);
    }
    ensure!(
        create,
        "The device key is missing. Restore it to open this pairing."
    );
    let builder_class = "android/security/keystore/KeyGenParameterSpec$Builder";
    let builder_signature = "Landroid/security/keystore/KeyGenParameterSpec$Builder;";
    let builder = env.new_object(
        builder_class,
        "(Ljava/lang/String;I)V",
        &[JValue::Object(&alias), JValue::Int(3)],
    )?;
    for (method, mode) in [
        ("setBlockModes", "GCM"),
        ("setEncryptionPaddings", "NoPadding"),
    ] {
        let entry = env.new_string(mode)?;
        let modes = env.new_object_array(1, "java/lang/String", &entry)?;
        env.call_method(
            &builder,
            method,
            format!("([Ljava/lang/String;){builder_signature}"),
            &[JValue::Object(&modes)],
        )?;
    }
    env.call_method(
        &builder,
        "setKeySize",
        format!("(I){builder_signature}"),
        &[JValue::Int(256)],
    )?;
    let spec = env
        .call_method(
            &builder,
            "build",
            "()Landroid/security/keystore/KeyGenParameterSpec;",
            &[],
        )?
        .l()?;
    let aes = env.new_string("AES")?;
    let generator = env
        .call_static_method(
            "javax/crypto/KeyGenerator",
            "getInstance",
            "(Ljava/lang/String;Ljava/lang/String;)Ljavax/crypto/KeyGenerator;",
            &[JValue::Object(&aes), JValue::Object(&provider)],
        )?
        .l()?;
    env.call_method(
        &generator,
        "init",
        "(Ljava/security/spec/AlgorithmParameterSpec;)V",
        &[JValue::Object(&spec)],
    )?;
    let key = env
        .call_method(generator, "generateKey", "()Ljavax/crypto/SecretKey;", &[])?
        .l()?;
    (!key.is_null())
        .then_some(key)
        .context("Could not create the Android device key")
}
