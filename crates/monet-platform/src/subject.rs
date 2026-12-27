//! Finds people and things in a picture, with a small model (U²-Net) that Windows runs itself. Nothing leaves this computer.

use windows::{
    AI::MachineLearning::{
        LearningModel, LearningModelBinding, LearningModelDevice, LearningModelDeviceKind, LearningModelSession, TensorFloat,
    },
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference},
    core::{HSTRING, Interface, Result},
};
use windows_collections::IIterable;

use crate::Image;

static MODEL: &[u8] = include_bytes!("../../../assets/models/u2netp.onnx");
/// The model sees a square of this size.
pub const SIDE: u32 = 320;

/// How much each pixel of a square of [`SIDE`] belongs to what stands out, 0 to 255. Takes about a second and a lot of memory, which Windows
/// keeps until the process ends.
pub fn find(picture: &Image) -> Result<Vec<u8>> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(MODEL)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    let model = LearningModel::LoadFromStream(&RandomAccessStreamReference::CreateFromStream(&stream)?)?;
    // The processor, because a graphics driver would take longer to start than this takes.
    let device = LearningModelDevice::Create(LearningModelDeviceKind::Cpu)?;
    let session = LearningModelSession::CreateFromModelOnDevice(&model, &device)?;
    let binding = LearningModelBinding::CreateFromSession(&session)?;
    let side = i64::from(SIDE);
    let shape: IIterable<i64> = vec![1, 3, side, side].into();
    let input = TensorFloat::CreateFromArray(&shape, &numbers(picture))?;
    binding.Bind(&model.InputFeatures()?.GetAt(0)?.Name()?, &input)?;
    let result = session.Evaluate(&binding, &HSTRING::new())?;
    // The first output is the finest.
    let output: TensorFloat = result.Outputs()?.Lookup(&model.OutputFeatures()?.GetAt(0)?.Name()?)?.cast()?;
    let values = output.GetAsVectorView()?;
    let mut cover = vec![0.0f32; (SIDE * SIDE) as usize];
    values.GetMany(0, &mut cover)?;
    Ok(cover.into_iter().map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8).collect())
}

/// Red, green and blue one after the other, as the model has learned them.
fn numbers(picture: &Image) -> Vec<f32> {
    let pixels = picture.bgra.as_chunks::<4>().0;
    let most = f32::from(pixels.iter().flat_map(|p| p[..3].iter()).copied().max().unwrap_or(0).max(1));
    let (w, h) = (picture.width, picture.height);
    // The mean of what lies under each point, so that nothing between the points is missed.
    let range = |i: u32, size: u32| (i * size / SIDE).min(size - 1)..((i + 1) * size).div_ceil(SIDE).clamp(1, size);
    let mut out = Vec::with_capacity((3 * SIDE * SIDE) as usize);
    for (channel, mean, spread) in [(2, 0.485, 0.229), (1, 0.456, 0.224), (0, 0.406, 0.225)] {
        for y in 0..SIDE {
            for x in 0..SIDE {
                let (mut sum, mut count) = (0u32, 0u32);
                for py in range(y, h) {
                    for px in range(x, w) {
                        sum += u32::from(pixels[(py * w + px) as usize][channel]);
                        count += 1;
                    }
                }
                out.push((sum as f32 / count.max(1) as f32 / most - mean) / spread);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_before_a_plain_ground() {
        // A dark bottle on a light ground.
        let (w, h) = (400u32, 300u32);
        let on = |x: u32, y: u32| (170..230).contains(&x) && (110..270).contains(&y) || (190..210).contains(&x) && (60..110).contains(&y);
        let dot = |i: u32| if on(i % w, i / w) { [30, 40, 140, 255] } else { [225, 220, 215, 255] };
        let picture = Image { width: w, height: h, bgra: (0..w * h).flat_map(dot).collect() };
        let cover = find(&picture).unwrap();
        let at = |x: u32, y: u32| cover[(y * SIDE / h * SIDE + x * SIDE / w) as usize];
        assert!(at(200, 200) > 200 && at(30, 30) < 30 && at(370, 280) < 30, "{} {} {}", at(200, 200), at(30, 30), at(370, 280));
    }
}
