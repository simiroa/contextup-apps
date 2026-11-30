//! The two things Windows already does: drawing PDF pages and reading printed text.

use std::path::Path;

use anyhow::{anyhow, Result};
use windows::core::HSTRING;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Globalization::Language;
use windows::Graphics::Imaging::BitmapDecoder;
use windows::Media::Ocr::OcrEngine;
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};

fn open(path: &Path) -> Result<PdfDocument> {
    // WinRT takes only absolute paths with backslashes.
    let absolute = std::path::absolute(path)?.to_string_lossy().replace('/', "\\");
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(absolute))?.get()?;
    Ok(PdfDocument::LoadFromFileAsync(&file)?.get()?)
}

pub fn pdf_pages(path: &Path) -> Result<u32> {
    Ok(open(path)?.PageCount()?)
}

/// One page as a PNG with the given long side.
pub fn pdf_page(path: &Path, index: u32, long_side: u32) -> Result<Vec<u8>> {
    let page = open(path)?.GetPage(index)?;
    let size = page.Size()?;
    let options = PdfPageRenderOptions::new()?;
    if size.Width > size.Height {
        options.SetDestinationWidth(long_side)?;
    } else {
        options.SetDestinationHeight(long_side)?;
    }
    let stream = InMemoryRandomAccessStream::new()?;
    page.RenderWithOptionsToStreamAsync(&stream, &options)?.get()?;
    let length = u32::try_from(stream.Size()?)?;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(length)?.get()?;
    let mut bytes = vec![0; length as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

/// Language tags the installed recognizers read, for example "ko".
pub fn ocr_languages() -> Vec<String> {
    let found = || -> Result<Vec<String>> {
        let mut tags = Vec::new();
        for language in OcrEngine::AvailableRecognizerLanguages()? {
            tags.push(language.LanguageTag()?.to_string());
        }
        Ok(tags)
    };
    found().unwrap_or_default()
}

/// The lines Windows reads in a PNG or JPEG.
pub fn ocr(picture: &[u8], language: &str) -> Result<String> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(picture)?;
    writer.StoreAsync()?.get()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    let bitmap = BitmapDecoder::CreateAsync(&stream)?.get()?.GetSoftwareBitmapAsync()?.get()?;
    let engine = OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&HSTRING::from(language))?)
        .map_err(|e| anyhow!("no recognizer for {language}: {e}"))?;
    let mut text = String::new();
    for line in engine.RecognizeAsync(&bitmap)?.get()?.Lines()? {
        text.push_str(&line.Text()?.to_string());
        text.push('\n');
    }
    Ok(text)
}
