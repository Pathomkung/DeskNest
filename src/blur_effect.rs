//! Native Windows Composition effect graph for an existing composition brush.
use windows::{
    core::{implement, Interface, Result, GUID, HSTRING, PCWSTR},
    Foundation::{IPropertyValue, PropertyValue},
    Graphics::Effects::{
        IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl,
    },
    Win32::{
        Foundation::{E_BOUNDS, E_INVALIDARG, E_NOTIMPL, E_POINTER},
        Graphics::Direct2D::{
            CLSID_D2D1GaussianBlur, Common::D2D1_BORDER_MODE_HARD,
            D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED,
        },
        System::WinRT::Graphics::Direct2D::{
            IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
            GRAPHICS_EFFECT_PROPERTY_MAPPING, GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT,
        },
    },
    UI::Composition::{CompositionBrush, CompositionEffectSourceParameter, Compositor},
};

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct GaussianBlur {
    source: CompositionEffectSourceParameter,
    amount: f32,
}

impl IGraphicsEffectSource_Impl for GaussianBlur_Impl {}

impl IGraphicsEffect_Impl for GaussianBlur_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::from("Blur"))
    }

    fn SetName(&self, _: &HSTRING) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for GaussianBlur_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(CLSID_D2D1GaussianBlur)
    }

    fn GetNamedPropertyMapping(
        &self,
        name: &PCWSTR,
        index: *mut u32,
        mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        if name.is_null() || index.is_null() || mapping.is_null() {
            return Err(E_POINTER.into());
        }
        // The interop ABI supplies a NUL-terminated name and two writable outputs.
        unsafe {
            let id = match name.to_string().map_err(|_| E_INVALIDARG)?.as_str() {
                "BlurAmount" | "StandardDeviation" => 0,
                "Optimization" => 1,
                "BorderMode" => 2,
                _ => return Err(E_INVALIDARG.into()),
            };
            index.write(id);
            mapping.write(GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT);
        }
        Ok(())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(3)
    }

    // D2D1_GAUSSIANBLUR_PROP order. A hard border keeps the sprite's edges
    // opaque when the sampling kernel extends beyond the backdrop.
    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        match index {
            0 => PropertyValue::CreateSingle(self.amount)?,
            1 => PropertyValue::CreateUInt32(D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED.0 as u32)?,
            2 => PropertyValue::CreateUInt32(D2D1_BORDER_MODE_HARD.0 as u32)?,
            _ => return Err(E_BOUNDS.into()),
        }
        .cast()
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        if index != 0 {
            return Err(E_BOUNDS.into());
        }
        self.source.cast()
    }
}

/// Create this brush when the backdrop or blur amount changes, then reuse it.
pub fn blur(
    compositor: &Compositor,
    source: &CompositionBrush,
    amount: f32,
) -> Result<CompositionBrush> {
    if !amount.is_finite() {
        return Err(E_INVALIDARG.into());
    }
    if amount <= 0. {
        return Ok(source.clone());
    }
    let input = HSTRING::from("Backdrop");
    let effect: IGraphicsEffect = GaussianBlur {
        source: CompositionEffectSourceParameter::Create(&input)?,
        amount: amount.min(250.),
    }
    .into();
    let factory = compositor.CreateEffectFactory(&effect)?;
    let brush = factory.CreateBrush()?;
    brush.SetSourceParameter(&input, source)?;
    brush.cast()
}
