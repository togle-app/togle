use anyhow::{Context, Result, anyhow, ensure};
use jni::objects::{JByteArray, JClass, JObject, JObjectArray, JString, JValue};
use jni::{JNIEnv, JavaVM};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::PathBuf;
use togle_native_reach::{AccountSession, JoinedDevice, service_folders};
use zeroize::Zeroizing;

use super::EXPO_BETA_SCOPE;

const PROVIDER: &str = "AndroidKeyStore";
const MAX: usize = 256 * 1024;

#[derive(Clone, Copy)]
pub enum Record {
    Account,
    Membership,
    Drafts,
    PictureDrafts,
    PersonalTasks,
    GeniDesktop,
    ReloadView,
}

impl Record {
    /// The ones that the device key seals for good.
    const KEPT: [Self; 6] = [
        Self::Account,
        Self::Drafts,
        Self::PictureDrafts,
        Self::PersonalTasks,
        Self::GeniDesktop,
        Self::Membership,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Account => "studio-account",
            Self::Membership => "paired-membership",
            Self::Drafts => "chat-drafts",
            Self::PictureDrafts => "chat-picture-drafts",
            Self::PersonalTasks => "personal-tasks",
            Self::GeniDesktop => "geni-desktop",
            Self::ReloadView => "dev-reload-view",
        }
    }

    fn limit(self) -> usize {
        match self {
            Self::PictureDrafts => 12 * 1024 * 1024,
            // Up to 32 drafts plus 32 pending replies, including escaped
            // Unicode and a separately bounded excerpt per message. The
            // replies to letters have a bound of their own.
            Self::Drafts => 3 * 1024 * 1024,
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
        ensure!((28..=limit + 28).contains(&bytes.len()), damaged());
        let (nonce, ciphertext) = bytes.split_at(12);
        let plaintext = self.cipher(record, ciphertext, Some(nonce))?;
        Ok(Some(Zeroizing::new(String::from_utf8(plaintext)?)))
    }

    pub fn save(&self, record: Record, text: &str) -> Result<()> {
        self.write(record, text)?
            .persist(self.0.join(record.name()))?;
        Ok(())
    }

    pub(super) fn take_reload_view(&self) -> Option<Zeroizing<String>> {
        let view = self.read(Record::ReloadView);
        fs::remove_file(self.0.join(Record::ReloadView.name())).ok()?;
        view.ok().flatten()
    }

    /// Keeps a record that nobody can read under another name, so a new one
    /// does not replace it.
    pub(super) fn set_aside(&self, record: Record) {
        let file = self.file(record);
        let _ = fs::rename(&file, file.with_extension("unread"));
    }

    pub(super) fn file(&self, record: Record) -> PathBuf {
        self.0.join(record.name())
    }

    pub fn forget_account(&self) -> Result<()> {
        match fs::remove_file(self.0.join(Record::Account.name())) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error).context("Could not clear the saved Togle sign-in"),
        }
    }

    pub(super) fn expo_personal_tasks(
        scope: &str,
        user: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>> {
        if scope != EXPO_BETA_SCOPE {
            return Ok(None);
        }
        with_expo_reader(user, |env, reader, context, user| {
            let data = JByteArray::from(
                env.call_static_method(
                    reader,
                    "readPersonalTasks",
                    "(Landroid/content/Context;Ljava/lang/String;)[B",
                    &[JValue::Object(context), JValue::Object(user)],
                )?
                .l()?,
            );
            if data.is_null() {
                return Ok(None);
            }
            Ok(Some(copy_expo_record(env, data)?))
        })
    }

    pub(super) fn recover_expo_pairing(
        &self,
        account: &AccountSession,
        scope: &str,
        at: u64,
    ) -> Result<()> {
        let path = self.0.join(Record::Membership.name());
        if scope != EXPO_BETA_SCOPE || path.try_exists()? {
            return Ok(());
        }
        ensure!(account.access(at).is_some(), "Sign in to Togle again");
        let Some((identity, book)) = read_expo_pairing(account.user())? else {
            return Ok(());
        };
        let paired = JoinedDevice::migrate_legacy_phone(
            std::str::from_utf8(&identity)?,
            std::str::from_utf8(&book)?,
            account.user(),
            EXPO_BETA_SCOPE,
            scope,
            at,
        )?;
        match self
            .write(Record::Membership, &paired)?
            .persist_noclobber(path)
        {
            Ok(_) => Ok(()),
            Err(error) if error.error.kind() == ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn write(&self, record: Record, text: &str) -> Result<tempfile::NamedTempFile> {
        ensure!(text.len() <= record.limit(), "The device data is too large");
        let sealed = self.cipher(record, text.as_bytes(), None)?;
        fs::create_dir_all(&self.0)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.0)?;
        file.write_all(&sealed)?;
        file.as_file().sync_all()?;
        Ok(file)
    }

    fn cipher(&self, record: Record, input: &[u8], nonce: Option<&[u8]>) -> Result<Vec<u8>> {
        // Android initializes this VM handle before opening the app window.
        let vm = unsafe { JavaVM::from_raw(ndk_context::android_context().vm().cast()) }?;
        let mut env = vm.attach_current_thread()?;
        let create = nonce.is_none() && self.empty()?;
        let result = env.with_local_frame(32, |env| transform(env, input, record, nonce, create));
        if env.exception_check()? {
            let problem = env.exception_occurred()?;
            env.exception_clear()?;
            if nonce.is_some()
                && env.is_instance_of(&problem, "javax/crypto/AEADBadTagException")?
            {
                return Err(damaged().into());
            }
            return Err(anyhow!(
                "Android could not open the device's encrypted storage"
            ));
        }
        result
    }

    /// The records of every Togle service need the same key, so none of them
    /// may lose it to a new one.
    fn empty(&self) -> Result<bool> {
        for folder in service_folders(&self.0)? {
            for record in Record::KEPT {
                if folder.join(record.name()).try_exists()? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

/// The record is there and the key too, and they do not fit.
fn damaged() -> std::io::Error {
    std::io::Error::new(ErrorKind::InvalidData, "The saved device data is invalid")
}

type ExpoPairing = (Zeroizing<Vec<u8>>, Zeroizing<Vec<u8>>);

fn read_expo_pairing(user: &str) -> Result<Option<ExpoPairing>> {
    with_expo_reader(user, |env, reader, context, user| {
        let records = JObjectArray::from(
            env.call_static_method(
                reader,
                "read",
                "(Landroid/content/Context;Ljava/lang/String;)[[B",
                &[JValue::Object(context), JValue::Object(user)],
            )?
            .l()?,
        );
        if records.is_null() {
            return Ok(None);
        }
        let identity = JByteArray::from(env.get_object_array_element(&records, 0)?);
        let book = JByteArray::from(env.get_object_array_element(&records, 1)?);
        Ok(Some((
            copy_expo_record(env, identity)?,
            copy_expo_record(env, book)?,
        )))
    })
}

fn copy_expo_record(env: &mut JNIEnv, record: JByteArray) -> Result<Zeroizing<Vec<u8>>> {
    let bytes = Zeroizing::new(env.convert_byte_array(&record)?);
    env.set_byte_array_region(&record, 0, &vec![0; bytes.len()])?;
    Ok(bytes)
}

fn with_expo_reader<T>(
    user: &str,
    read: impl FnOnce(&mut JNIEnv, JClass, &JObject, &JString) -> Result<Option<T>>,
) -> Result<Option<T>> {
    let android = ndk_context::android_context();
    // Android keeps the application context and VM handles alive for the native app.
    let vm = unsafe { JavaVM::from_raw(android.vm().cast()) }?;
    let context = unsafe { JObject::from_raw(android.context().cast()) };
    let mut env = vm.attach_current_thread()?;
    let result = env.with_local_frame(16, |env| {
        let package = JString::from(
            env.call_method(&context, "getPackageName", "()Ljava/lang/String;", &[])?
                .l()?,
        );
        if env.get_string(&package)?.to_str()? != "app.togle.mobile" {
            return Ok(None);
        }
        // A Rust worker is attached to the VM without an application loader on its stack.
        let loader = env
            .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
            .l()?;
        let name = env.new_string("app.togle.devhost.ExpoPairing")?;
        let reader = JClass::from(
            env.call_method(
                loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&name)],
            )?
            .l()?,
        );
        let user = env.new_string(user)?;
        read(env, reader, &context, &user)
    });
    if env.exception_check()? {
        env.exception_clear()?;
        return Err(anyhow!(
            "Android could not read the saved Expo device record"
        ));
    }
    result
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
    let alias = env.new_string(format!(
        "app.togle.native.{}.device-store-v1",
        super::device_channel()
    ))?;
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
