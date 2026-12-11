//! UI Automation on the field thread: one call per [`FieldSource`] method. The thread joins the multithreaded
//! apartment and owns no windows, as Microsoft directs for clients that may touch any UI. COM objects never leave it.

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Variant::{VARIANT, VT_BOOL, VT_UNKNOWN, VariantClear};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationCacheRequest, IUIAutomationElement,
    IUIAutomationTextPattern, IUIAutomationTextRange, TextPatternRangeEndpoint_End,
    TextPatternRangeEndpoint_Start, TextUnit_Character, UIA_ControlTypePropertyId,
    UIA_IsPasswordPropertyId, UIA_IsReadOnlyAttributeId, UIA_IsTextPatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId, UIA_PROPERTY_ID, UIA_ProcessIdPropertyId,
    UIA_TextPatternId, UIA_ValueIsReadOnlyPropertyId,
};
use windows::core::IUnknown;

use crate::field::{FieldSource, FocusedFacts, ReadOnly, Selection, Side};
use crate::limits::{CONTEXT_READ_CAP, CONTEXT_SPAN, UIA_TIMEOUT_MS};

/// Leaves the apartment when dropped, after every COM object of the source is released.
struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: balances the successful `CoInitializeEx` that made this value, on the same thread.
        unsafe { CoUninitialize() };
    }
}

/// UI Automation, created on the field thread. Fields drop in order: the COM objects before the apartment.
pub(crate) struct UiaSource {
    automation: IUIAutomation2,
    cache: IUIAutomationCacheRequest,
    mixed: Option<IUnknown>,
    _apartment: Apartment,
}

/// The focused element as captured, its Text pattern, and the one selection range once read.
pub(crate) struct UiaField {
    element: IUIAutomationElement,
    text: IUIAutomationTextPattern,
    selection: Option<IUIAutomationTextRange>,
}

/// A VARIANT cleared when dropped, so a string or interface it holds is released.
struct Variant(VARIANT);

impl Drop for Variant {
    fn drop(&mut self) {
        // SAFETY: the VARIANT was filled by a UI Automation call and is cleared once, here.
        let _ = unsafe { VariantClear(&mut self.0) };
    }
}

impl Variant {
    /// The boolean it holds, if it holds one.
    fn as_bool(&self) -> Option<bool> {
        // SAFETY: the discriminant is read first, and the union member read is the one it names.
        unsafe {
            let inner = &self.0.Anonymous.Anonymous;
            (inner.vt == VT_BOOL).then(|| inner.Anonymous.boolVal.as_bool())
        }
    }

    /// The interface it holds, if it holds one.
    fn as_unknown(&self) -> Option<IUnknown> {
        // SAFETY: as above; the interface is cloned (AddRef), and the VARIANT keeps its own reference.
        unsafe {
            let inner = &self.0.Anonymous.Anonymous;
            if inner.vt == VT_UNKNOWN {
                (*inner.Anonymous.punkVal).clone()
            } else {
                None
            }
        }
    }
}

impl UiaSource {
    /// Joins the multithreaded apartment and creates `CUIAutomation8` with short timeouts and without moving
    /// focus. `None` when any step fails: then every read gives nothing, and pastes go ahead.
    pub(crate) fn create() -> Option<UiaSource> {
        // SAFETY: called on the field thread, which no one else initialises. S_FALSE (already in the MTA) also
        // needs balancing, and `is_ok` covers it; a mode change refusal does not.
        if !unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok() {
            return None;
        }
        let apartment = Apartment;
        // SAFETY: plain COM creation on an initialised thread; the interface is released by its own Drop.
        let automation: IUIAutomation2 =
            unsafe { CoCreateInstance(&CUIAutomation8, None::<&IUnknown>, CLSCTX_INPROC_SERVER) }
                .ok()?;
        // SAFETY: plain method calls on a live interface; each result is checked.
        let cache = unsafe {
            automation.SetConnectionTimeout(UIA_TIMEOUT_MS).ok()?;
            automation.SetTransactionTimeout(UIA_TIMEOUT_MS).ok()?;
            automation.SetAutoSetFocus(false).ok()?;
            let cache = automation.CreateCacheRequest().ok()?;
            for property in [
                UIA_ProcessIdPropertyId,
                UIA_ControlTypePropertyId,
                UIA_IsPasswordPropertyId,
                UIA_IsTextPatternAvailablePropertyId,
                UIA_IsValuePatternAvailablePropertyId,
                UIA_ValueIsReadOnlyPropertyId,
            ] {
                cache.AddProperty(property).ok()?;
            }
            cache.AddPattern(UIA_TextPatternId).ok()?;
            cache
        };
        // SAFETY: plain method call; without it a mixed read-only state reads as unknown.
        let mixed = unsafe { automation.ReservedMixedAttributeValue() }.ok();
        Some(UiaSource {
            automation,
            cache,
            mixed,
            _apartment: apartment,
        })
    }

    fn cached_bool(element: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> Option<bool> {
        // SAFETY: plain method call on a live element built with this property cached.
        let value = Variant(unsafe { element.GetCachedPropertyValue(property) }.ok()?);
        value.as_bool()
    }

    fn read_only(&self, range: &IUIAutomationTextRange) -> ReadOnly {
        // SAFETY: plain method call on a live range.
        let Ok(value) = (unsafe { range.GetAttributeValue(UIA_IsReadOnlyAttributeId) }) else {
            return ReadOnly::Unknown;
        };
        let value = Variant(value);
        match value.as_bool() {
            Some(true) => ReadOnly::Yes,
            Some(false) => ReadOnly::No,
            None if value.as_unknown().is_some() && value.as_unknown() == self.mixed => {
                ReadOnly::Mixed
            }
            None => ReadOnly::Unknown,
        }
    }

    /// The selection's one range, or `None` for no caret, several ranges, or a failed read.
    fn one_selection(text: &IUIAutomationTextPattern) -> Option<IUIAutomationTextRange> {
        // SAFETY: plain method calls on a live pattern and the array it returns.
        unsafe {
            let ranges = text.GetSelection().ok()?;
            if ranges.Length().ok()? != 1 {
                return None;
            }
            ranges.GetElement(0).ok()
        }
    }
}

impl FieldSource for UiaSource {
    type Field = UiaField;

    fn capture(&mut self) -> Option<(FocusedFacts, UiaField)> {
        // SAFETY: plain method calls on live interfaces; each result is checked.
        let element = unsafe { self.automation.GetFocusedElementBuildCache(&self.cache) }.ok()?;
        // SAFETY: as above, reading properties the request cached.
        let (pid, control_type) = unsafe {
            (
                element.CachedProcessId().ok()?,
                element.CachedControlType().ok()?,
            )
        };
        let has_text_pattern =
            Self::cached_bool(&element, UIA_IsTextPatternAvailablePropertyId) == Some(true);
        let has_value_pattern =
            Self::cached_bool(&element, UIA_IsValuePatternAvailablePropertyId) == Some(true);
        let facts = FocusedFacts {
            pid: u32::try_from(pid).ok()?,
            control_type: control_type.0,
            is_password: Self::cached_bool(&element, UIA_IsPasswordPropertyId),
            has_text_pattern,
            value_read_only: if has_value_pattern {
                Self::cached_bool(&element, UIA_ValueIsReadOnlyPropertyId)
            } else {
                None
            },
        };
        // Without the Text pattern the element is not a field Sorello reads, so there is nothing to hold.
        if !has_text_pattern {
            return None;
        }
        // SAFETY: plain method call for a pattern the request cached.
        let text: IUIAutomationTextPattern =
            unsafe { element.GetCachedPatternAs(UIA_TextPatternId) }.ok()?;
        Some((
            facts,
            UiaField {
                element,
                text,
                selection: None,
            },
        ))
    }

    fn selection(&mut self, field: &mut UiaField) -> Selection {
        let Some(range) = Self::one_selection(&field.text) else {
            return Selection::NotOne;
        };
        let read_only = self.read_only(&range);
        field.selection = Some(range);
        Selection::One(read_only)
    }

    fn still_focused(&mut self, field: &UiaField) -> bool {
        // SAFETY: plain method calls on live interfaces; a failure reads as "moved".
        unsafe {
            let Ok(now) = self.automation.GetFocusedElement() else {
                return false;
            };
            let same = self
                .automation
                .CompareElements(&field.element, &now)
                .is_ok_and(|same| same.as_bool());
            // A password state that cannot be read counts as a password field.
            same && now
                .CurrentIsPassword()
                .is_ok_and(|password| !password.as_bool())
        }
    }

    fn side(&mut self, field: &UiaField, side: Side) -> Option<Vec<u16>> {
        let selection = field.selection.as_ref()?;
        let span = i32::try_from(CONTEXT_SPAN).ok()?;
        let cap = i32::try_from(CONTEXT_READ_CAP).ok()?;
        // SAFETY: plain method calls on live ranges; the clone is this function's and is released at its end.
        unsafe {
            let range = selection.Clone().ok()?;
            match side {
                Side::Before => {
                    range
                        .MoveEndpointByRange(
                            TextPatternRangeEndpoint_End,
                            selection,
                            TextPatternRangeEndpoint_Start,
                        )
                        .ok()?;
                    range
                        .MoveEndpointByUnit(
                            TextPatternRangeEndpoint_Start,
                            TextUnit_Character,
                            -span,
                        )
                        .ok()?;
                }
                Side::After => {
                    range
                        .MoveEndpointByRange(
                            TextPatternRangeEndpoint_Start,
                            selection,
                            TextPatternRangeEndpoint_End,
                        )
                        .ok()?;
                    range
                        .MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, span)
                        .ok()?;
                }
            }
            let text = range.GetText(cap).ok()?;
            Some(text.to_vec())
        }
    }

    fn same_selection(&mut self, field: &UiaField) -> bool {
        let Some(kept) = field.selection.as_ref() else {
            return false;
        };
        let Some(now) = Self::one_selection(&field.text) else {
            return false;
        };
        // SAFETY: plain method calls on live ranges; 0 means the endpoints are at the same place.
        unsafe {
            kept.CompareEndpoints(
                TextPatternRangeEndpoint_Start,
                &now,
                TextPatternRangeEndpoint_Start,
            ) == Ok(0)
                && kept.CompareEndpoints(
                    TextPatternRangeEndpoint_End,
                    &now,
                    TextPatternRangeEndpoint_End,
                ) == Ok(0)
        }
    }
}
