use super::{MAX_IMAGE_BYTES, PickResult};
use anyhow::{Context, Result, ensure};
use block2::StackBlock;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_foundation::{
    NSArray, NSFileCoordinator, NSFileCoordinatorReadingOptions, NSObject, NSObjectProtocol, NSURL,
};
use objc2_ui_kit::{
    UIDocumentPickerDelegate, UIDocumentPickerViewController, UIModalPresentationStyle, UIView,
};
use objc2_uniform_type_identifiers::{UTTypeJPEG, UTTypePNG};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::RefCell,
    ffi::{CStr, OsStr},
    fs::File,
    io::Read,
    os::unix::ffi::OsStrExt,
    path::Path,
    ptr::NonNull,
    sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
};
use zeroize::Zeroizing;

define_class!(
    // SAFETY: UIKit calls its document picker delegate on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RefCell<Option<SyncSender<PickResult>>>]
    struct DocumentDelegate;

    unsafe impl NSObjectProtocol for DocumentDelegate {}

    unsafe impl UIDocumentPickerDelegate for DocumentDelegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        #[allow(non_snake_case)]
        fn documentPicker_didPickDocumentsAtURLs(&self, _: &UIDocumentPickerViewController, urls: &NSArray<NSURL>) {
            let Some(sender) = self.ivars().borrow_mut().take() else { return };
            let Some(url) = urls.firstObject().filter(|_| urls.count() == 1) else {
                let _ = sender.try_send(Err(anyhow::anyhow!("Choose one image")));
                return;
            };
            let worker_sender = sender.clone();
            let worker = std::thread::Builder::new().name("togle-ios-image-picker".into()).spawn(move || {
                let result = autoreleasepool(|_| read_document(&url));
                let _ = worker_sender.try_send(result.map(Some));
            });
            if let Err(error) = worker {
                let _ = sender.try_send(Err(error.into()));
            }
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        #[allow(non_snake_case)]
        fn documentPickerWasCancelled(&self, _: &UIDocumentPickerViewController) {
            if let Some(sender) = self.ivars().borrow_mut().take() {
                let _ = sender.try_send(Ok(None));
            }
        }
    }
);

pub(in crate::phone) struct Picker {
    controller: Retained<UIDocumentPickerViewController>,
    _delegate: Retained<DocumentDelegate>,
    result: Receiver<PickResult>,
}

impl Picker {
    pub fn open(frame: &eframe::Frame) -> Result<Self> {
        let main =
            MainThreadMarker::new().context("The image picker needs the UIKit main thread")?;
        let handle = frame
            .window_handle()
            .context("The Togle window is unavailable")?;
        let RawWindowHandle::UiKit(view) = handle.as_raw() else {
            anyhow::bail!("The image picker needs an iOS window");
        };
        // SAFETY: The borrowed Winit handle identifies its live UIView on this main thread.
        let view = unsafe { view.ui_view.cast::<UIView>().as_ref() };
        let presenter = view
            .window()
            .and_then(|window| window.rootViewController())
            .context("The Togle window is unavailable")?;
        ensure!(
            presenter.presentedViewController().is_none() && !presenter.isBeingDismissed(),
            "Close the current window before choosing an image"
        );

        let (sender, result) = sync_channel(1);
        let delegate = DocumentDelegate::alloc(main).set_ivars(RefCell::new(Some(sender)));
        // SAFETY: The delegate inherits NSObject's initializer and stores its sender above.
        let delegate: Retained<DocumentDelegate> = unsafe { msg_send![super(delegate), init] };
        // SAFETY: These are the platform's immutable PNG and JPEG type objects on iOS 15 and later.
        let allowed_types = unsafe { [UTTypePNG, UTTypeJPEG] };
        let types = NSArray::from_slice(&allowed_types);
        let controller = UIDocumentPickerViewController::initForOpeningContentTypes_asCopy(
            UIDocumentPickerViewController::alloc(main),
            &types,
            false,
        );
        controller.setAllowsMultipleSelection(false);
        controller.setModalPresentationStyle(UIModalPresentationStyle::FullScreen);
        controller.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        presenter.presentViewController_animated_completion(&controller, true, None);
        Ok(Self {
            controller,
            _delegate: delegate,
            result,
        })
    }

    pub(super) fn take(&self) -> Option<PickResult> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err(anyhow::anyhow!("The image picker stopped")))
            }
        }
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        self.controller.setDelegate(None);
    }
}

struct ScopedAccess<'a>(&'a NSURL);

impl Drop for ScopedAccess<'_> {
    fn drop(&mut self) {
        // SAFETY: A successful start on this URL owns one matching stop.
        unsafe { self.0.stopAccessingSecurityScopedResource() };
    }
}

fn read_document(url: &NSURL) -> Result<(String, Zeroizing<Vec<u8>>)> {
    ensure!(url.isFileURL(), "Choose a PNG or JPEG file");
    // SAFETY: The document picker gave this exact URL to the app after the user's selection.
    ensure!(
        unsafe { url.startAccessingSecurityScopedResource() },
        "Could not open the selected image"
    );
    let _access = ScopedAccess(url);
    let name = url
        .lastPathComponent()
        .map_or_else(|| "Image".into(), |name| name.to_string());
    let result = RefCell::new(None);
    let reader = StackBlock::new(|coordinated: NonNull<NSURL>| {
        // SAFETY: The file coordinator keeps the supplied URL alive for this accessor call.
        let coordinated = unsafe { coordinated.as_ref() };
        result.replace(Some(read_file(coordinated)));
    });
    let coordinator = NSFileCoordinator::new();
    let mut error = None;
    coordinator.coordinateReadingItemAtURL_options_error_byAccessor(
        url,
        NSFileCoordinatorReadingOptions::empty(),
        Some(&mut error),
        &reader,
    );
    ensure!(error.is_none(), "Could not open the selected image");
    let bytes = result.take().context("The image could not be read")??;
    Ok((name, bytes))
}

fn read_file(url: &NSURL) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(url.isFileURL(), "Choose a PNG or JPEG file");
    // SAFETY: This local file URL owns the representation for the duration of this accessor.
    let path = unsafe { CStr::from_ptr(url.fileSystemRepresentation().as_ptr()) };
    let path = Path::new(OsStr::from_bytes(path.to_bytes()));
    let metadata = path
        .symlink_metadata()
        .context("Could not read the selected image")?;
    ensure!(
        metadata.is_file() && (1..=MAX_IMAGE_BYTES as u64).contains(&metadata.len()),
        "Choose a PNG or JPEG image up to 8 MB"
    );
    let file = File::open(path).context("Could not read the selected image")?;
    let mut bytes = Zeroizing::new(Vec::with_capacity(metadata.len() as usize));
    file.take((MAX_IMAGE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .context("Could not read the selected image")?;
    ensure!(
        bytes.len() as u64 == metadata.len(),
        "The image changed while it was being read"
    );
    Ok(bytes)
}
