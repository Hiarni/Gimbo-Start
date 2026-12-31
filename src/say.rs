//! What screen readers are told about the windows this program draws itself. Everything here runs
//! only once a reader asks; the window's own thread answers, so nothing is shared.

// the names Windows gives its numbers
#![allow(non_upper_case_globals)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows::core::{BOOL, BSTR, IUnknown, IUnknownImpl, Interface, PCWSTR, Result, implement};

use crate::app::{App, peek, with};
use crate::gfx::Rect;
use crate::menu::{Kind, Spot, What};
use crate::util::tr;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Win {
    Menu,
    Popup,
    Settings,
}
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Role {
    #[default]
    Button,
    Item,
    Edit,
    Tab,
    Head,
    /// a switch
    Check,
    Slider,
}
/// What a node stands for in its window.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Is {
    #[default]
    Search,
    Spot(Spot),
    At(usize),
}
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Node {
    pub id: i32,
    /// what it is, whatever it says at the moment
    pub key: String,
    pub name: String,
    /// what else is written there
    pub more: String,
    pub role: Role,
    pub r: Rect,
    pub on: Option<bool>,
    pub is: Is,
    /// scrolled out of sight
    pub off: bool,
    /// of a text field
    pub value: Option<String>,
    /// of a slider: value, least, most, step
    pub range: Option<[u32; 4]>,
}

thread_local! {
    /// a reader has asked for a window of ours
    static ASKED: Cell<bool> = const { Cell::new(false) };
    /// the lists read last; a reader asks for one thing after another
    static KEPT: RefCell<Vec<(Win, Rc<Vec<Node>>)>> = const { RefCell::new(Vec::new()) };
    /// what was told last; 0 = the choices themselves
    static LAST: RefCell<Option<(Win, i32, State)>> = const { RefCell::new(None) };
}

type State = (Option<bool>, Option<u32>);

/// The same thing keeps its number when the list around it changes.
fn number(v: &mut Vec<Node>) {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut seen = std::collections::HashMap::new();
    for n in v {
        let mut h = DefaultHasher::new();
        (n.role as u8, &n.key).hash(&mut h);
        let k = h.finish();
        let c: &mut u64 = seen.entry(k).or_default();
        *c += 1;
        // 0 is the window itself
        n.id = ((k ^ c.wrapping_mul(0x9E37_79B9_7F4A_7C15)) >> 33) as i32 | 1;
    }
}

impl App {
    pub fn nodes(&self, w: Win) -> Vec<Node> {
        let mut v = match w {
            // what is hidden has nothing to press
            Win::Menu if !self.menu.shown => Vec::new(),
            Win::Popup if !self.popup.shown => Vec::new(),
            Win::Menu => self.menu_nodes(),
            Win::Popup => self.popup_nodes(),
            Win::Settings => self.set_nodes(),
        };
        number(&mut v);
        v
    }
    fn menu_nodes(&self) -> Vec<Node> {
        let node = |name: String, more: String, role, r, is| Node { key: name.clone(), name, more, role, r, is, ..Default::default() };
        let mut v = vec![node(tr("Suche", "Search").into(), String::new(), Role::Edit, self.menu.search, Is::Search)];
        for (i, c) in self.menu.cells.iter().enumerate() {
            let (name, more) = self.spoken(c);
            if name.is_empty() || matches!(c.kind, Kind::Line | Kind::Frame) {
                continue;
            }
            let role = match c.kind {
                Kind::Head | Kind::Hint => Role::Head,
                Kind::Icon | Kind::Sign | Kind::Link => Role::Button,
                Kind::Tab => Role::Tab,
                _ => Role::Item,
            };
            let r = self.spot_rect(Spot::Cell(i));
            let p = self.menu.panes[c.pane].r;
            let mut n = node(name, more, role, r, Is::Spot(Spot::Cell(i)));
            n.off = r.bottom() <= p.y || r.y >= p.bottom();
            n.key = match &c.what {
                What::App(t, _) => format!("a {t}"),
                What::Hit(h) => format!("{h:?}"),
                // their text changes all the time
                What::Widget(_) | What::Place(_) | What::Music(_) | What::Month(_) | What::Page(_) => format!("{:?}", c.what),
                _ => format!("{} {}", c.label, c.sub),
            };
            n.on = match c.what {
                What::Page(id) => Some(id == self.page()),
                What::Folder(ref f) => Some(self.menu.open.contains(f)),
                _ => None,
            };
            v.push(n);
        }
        for s in [Spot::Update, Spot::User, Spot::All, Spot::Power, Spot::More] {
            let r = self.spot_rect(s);
            if r.w > 0.0 {
                v.push(node(self.spot_name(s), String::new(), Role::Button, r, Is::Spot(s)));
            }
        }
        v
    }
    fn popup_nodes(&self) -> Vec<Node> {
        // the same words in the choices of another program are something else
        let r = self.popup_rects();
        self.popup.items.iter().zip(r).enumerate().map(|(i, (it, r))| Node { key: format!("{} {}", self.popup.filled, it.label), name: if it.side.as_ref().is_some_and(crate::menu::as_admin) { format!("{} · {}", it.label, crate::util::tr("Administrator", "administrator")) } else { it.label.clone() }, role: Role::Item, r, on: it.on, is: Is::At(i), off: r.bottom() <= 0.0 || r.y >= self.popup.hgt, ..Default::default() }).collect()
    }
    fn focused(&self, w: Win, v: &[Node]) -> Option<usize> {
        let is = match w {
            Win::Menu => self.menu.active.map_or(Is::Search, Is::Spot),
            Win::Popup => Is::At(self.popup.active?),
            Win::Settings => Is::At(self.set_focus()?),
        };
        v.iter().position(|n| n.is == is).or_else(|| (w == Win::Menu && !v.is_empty()).then_some(0))
    }
    /// The keyboard writes there: the window is in front, and no choices lie over it.
    fn in_front(&self, w: Win) -> bool {
        let f = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        match w {
            Win::Popup => self.popup.shown && (f == self.menu.h || f == self.set.h),
            _ if self.popup.shown && self.popup.active.is_some() => false,
            Win::Menu => f == self.menu.h,
            Win::Settings => f == self.set.h,
        }
    }
    fn title(&self, w: Win) -> String {
        match w {
            Win::Menu => tr("Startmenü", "Start menu").into(),
            Win::Popup if self.popup.title.is_empty() => tr("Auswahl", "Choices").into(),
            Win::Popup => self.popup.title.clone(),
            Win::Settings => tr("Gimbo Start – Einstellungen", "Gimbo Start – Settings").into(),
        }
    }
    fn scale_of(&self, w: Win) -> f32 {
        match w {
            Win::Menu => self.menu.scale,
            Win::Popup => self.popup.scale,
            Win::Settings => self.set.scale,
        }
    }
}

fn gone() -> windows::core::Error {
    windows::core::HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into()
}
/// "There is none" is no error for a reader, but the interfaces know only pointers.
fn none<T>() -> Result<T> {
    Err(windows::core::Error::empty())
}

fn list(w: Win) -> Result<Rc<Vec<Node>>> {
    if let Some(v) = KEPT.with(|k| k.borrow().iter().find(|x| x.0 == w).map(|x| x.1.clone())) {
        return Ok(v);
    }
    let v = Rc::new(peek(|a| a.nodes(w)).ok_or_else(gone)?);
    KEPT.with(|k| k.borrow_mut().push((w, v.clone())));
    Ok(v)
}

/// The window itself.
#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot)]
struct Root {
    h: HWND,
    w: Win,
}
#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IInvokeProvider, IValueProvider, IRangeValueProvider, IScrollItemProvider, ISelectionItemProvider, IToggleProvider)]
struct Part {
    h: HWND,
    w: Win,
    id: i32,
}
impl Part {
    fn node(&self) -> Result<Node> {
        list(self.w)?.iter().find(|n| n.id == self.id).cloned().ok_or_else(gone)
    }
    /// Later, once the reader has its answer: what it starts may open windows.
    fn ask(&self, act: bool) -> Result<()> {
        unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(self.h), crate::app::WM_SAY, WPARAM(act as usize), LPARAM(self.id as isize)) }
    }
}
fn part(h: HWND, w: Win, id: i32) -> IRawElementProviderFragment {
    Part { h, w, id }.into()
}
fn root(h: HWND, w: Win) -> IRawElementProviderFragmentRoot {
    Root { h, w }.into()
}
fn on_screen(h: HWND, w: Win, r: Rect) -> UiaRect {
    let mut o = POINT::default();
    unsafe {
        let _ = ClientToScreen(h, &mut o);
    }
    let k = peek(|a| a.scale_of(w)).unwrap_or(1.0);
    UiaRect { left: (o.x as f32 + r.x * k) as f64, top: (o.y as f32 + r.y * k) as f64, width: (r.w * k) as f64, height: (r.h * k) as f64 }
}

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }
    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        none()
    }
    fn GetPropertyValue(&self, p: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(match p {
            UIA_ControlTypePropertyId => (if self.w == Win::Popup { UIA_MenuControlTypeId } else { UIA_WindowControlTypeId }).0.into(),
            UIA_NamePropertyId => BSTR::from(peek(|a| a.title(self.w)).unwrap_or_default()).into(),
            UIA_IsKeyboardFocusablePropertyId | UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => true.into(),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        unsafe { UiaHostProviderFromHwnd(self.h) }
    }
}
impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, d: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let v = list(self.w)?;
        let n = match d {
            NavigateDirection_FirstChild => v.first(),
            NavigateDirection_LastChild => v.last(),
            _ => None,
        };
        n.map_or_else(none, |n| Ok(part(self.h, self.w, n.id)))
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        // the window has one of its own
        Ok(std::ptr::null_mut())
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        // the window knows it
        Ok(UiaRect::default())
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }
    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(root(self.h, self.w))
    }
}
impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let hit = |r: &UiaRect| x >= r.left && y >= r.top && x < r.left + r.width && y < r.top + r.height;
        let v = list(self.w)?;
        // later ones lie on top
        match v.iter().rev().find(|n| !n.off && hit(&on_screen(self.h, self.w, n.r))) {
            Some(n) => Ok(part(self.h, self.w, n.id)),
            None => Ok(Root { h: self.h, w: self.w }.into()),
        }
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let v = list(self.w)?;
        let i = peek(|a| a.focused(self.w, &v)).flatten();
        i.map_or_else(none, |i| Ok(part(self.h, self.w, v[i].id)))
    }
}

impl IRawElementProviderSimple_Impl for Part_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }
    fn GetPatternProvider(&self, p: UIA_PATTERN_ID) -> Result<IUnknown> {
        let n = self.node()?;
        match p {
            UIA_InvokePatternId if !matches!(n.role, Role::Edit | Role::Slider | Role::Head) => self.to_object().to_interface::<IInvokeProvider>().cast(),
            UIA_RangeValuePatternId if n.range.is_some() => self.to_object().to_interface::<IRangeValueProvider>().cast(),
            UIA_ValuePatternId if n.role == Role::Edit => self.to_object().to_interface::<IValueProvider>().cast(),
            UIA_ScrollItemPatternId => self.to_object().to_interface::<IScrollItemProvider>().cast(),
            UIA_TogglePatternId if n.role == Role::Check => self.to_object().to_interface::<IToggleProvider>().cast(),
            UIA_SelectionItemPatternId if n.role != Role::Check && (n.role == Role::Tab || n.on.is_some()) => self.to_object().to_interface::<ISelectionItemProvider>().cast(),
            _ => none(),
        }
    }
    fn GetPropertyValue(&self, p: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let n = self.node()?;
        Ok(match p {
            UIA_NamePropertyId => BSTR::from(n.name).into(),
            UIA_HelpTextPropertyId if !n.more.is_empty() => BSTR::from(n.more).into(),
            // for whoever does not read a selection
            UIA_ItemStatusPropertyId if n.on.is_some() && n.role != Role::Check => BSTR::from(if n.on == Some(true) { tr("an", "on") } else { tr("aus", "off") }).into(),
            UIA_ControlTypePropertyId => match n.role {
                Role::Button => UIA_ButtonControlTypeId,
                Role::Item if self.w == Win::Popup => UIA_MenuItemControlTypeId,
                Role::Item => UIA_ListItemControlTypeId,
                Role::Edit => UIA_EditControlTypeId,
                Role::Tab => UIA_TabItemControlTypeId,
                Role::Head => UIA_TextControlTypeId,
                Role::Check => UIA_CheckBoxControlTypeId,
                Role::Slider => UIA_SliderControlTypeId,
            }
            .0
            .into(),
            UIA_HasKeyboardFocusPropertyId => {
                let v = list(self.w)?;
                (peek(|a| a.focused(self.w, &v).filter(|_| a.in_front(self.w))).flatten().is_some_and(|i| v[i].id == self.id)).into()
            }
            UIA_IsKeyboardFocusablePropertyId => (n.role != Role::Head).into(),
            UIA_IsEnabledPropertyId | UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => true.into(),
            UIA_IsOffscreenPropertyId => n.off.into(),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        none()
    }
}
impl IRawElementProviderFragment_Impl for Part_Impl {
    fn Navigate(&self, d: NavigateDirection) -> Result<IRawElementProviderFragment> {
        if d == NavigateDirection_Parent {
            return Ok(Root { h: self.h, w: self.w }.into());
        }
        let v = list(self.w)?;
        let i = v.iter().position(|n| n.id == self.id).ok_or_else(gone)?;
        let n = match d {
            NavigateDirection_NextSibling => v.get(i + 1),
            NavigateDirection_PreviousSibling => i.checked_sub(1).and_then(|i| v.get(i)),
            _ => None,
        };
        n.map_or_else(none, |n| Ok(part(self.h, self.w, n.id)))
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        unsafe {
            let a = SafeArrayCreateVector(VT_I4, 0, 2);
            if a.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            for (i, v) in [UiaAppendRuntimeId as i32, self.id].iter().enumerate() {
                if let Err(e) = SafeArrayPutElement(a, &(i as i32), v as *const i32 as *const _) {
                    let _ = SafeArrayDestroy(a);
                    return Err(e);
                }
            }
            Ok(a)
        }
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(on_screen(self.h, self.w, self.node()?.r))
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }
    fn SetFocus(&self) -> Result<()> {
        self.ask(false)
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(root(self.h, self.w))
    }
}
impl IInvokeProvider_Impl for Part_Impl {
    fn Invoke(&self) -> Result<()> {
        self.ask(true)
    }
}
impl IScrollItemProvider_Impl for Part_Impl {
    fn ScrollIntoView(&self) -> Result<()> {
        self.ask(false)
    }
}
impl ISelectionItemProvider_Impl for Part_Impl {
    fn Select(&self) -> Result<()> {
        self.ask(true)
    }
    fn AddToSelection(&self) -> Result<()> {
        self.ask(true)
    }
    fn RemoveFromSelection(&self) -> Result<()> {
        Err(windows::core::HRESULT(UIA_E_INVALIDOPERATION as i32).into())
    }
    fn IsSelected(&self) -> Result<BOOL> {
        Ok((self.node()?.on == Some(true)).into())
    }
    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        Ok(Root { h: self.h, w: self.w }.into())
    }
}
impl IToggleProvider_Impl for Part_Impl {
    fn Toggle(&self) -> Result<()> {
        self.ask(true)
    }
    fn ToggleState(&self) -> Result<ToggleState> {
        Ok(if self.node()?.on == Some(true) { ToggleState_On } else { ToggleState_Off })
    }
}
impl IValueProvider_Impl for Part_Impl {
    fn SetValue(&self, s: &PCWSTR) -> Result<()> {
        let s = unsafe { s.to_string() }.map_err(|_| windows::core::Error::from(E_INVALIDARG))?;
        if self.node()?.is != Is::Search {
            return Err(windows::core::HRESULT(UIA_E_INVALIDOPERATION as i32).into());
        }
        with(|a| {
            a.menu.q.clear();
            a.menu.q.insert(&s);
            a.typed();
        })
        .ok_or_else(gone)
    }
    fn Value(&self) -> Result<BSTR> {
        let n = self.node()?;
        Ok(match n.value {
            Some(v) => BSTR::from(v),
            None => peek(|a| BSTR::from(a.menu.q.text())).unwrap_or_default(),
        })
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        // in the settings it is typed into the field
        Ok((self.node()?.is != Is::Search).into())
    }
}
impl Part_Impl {
    fn range(&self, i: usize) -> Result<f64> {
        self.node()?.range.map(|r| r[i] as f64).ok_or_else(gone)
    }
}
impl IRangeValueProvider_Impl for Part_Impl {
    fn SetValue(&self, v: f64) -> Result<()> {
        match self.node()?.is {
            Is::At(i) if v.is_finite() => with(|a| a.slide_to(i, v.round() as u32)).ok_or_else(gone),
            _ => Err(E_INVALIDARG.into()),
        }
    }
    fn Value(&self) -> Result<f64> {
        self.range(0)
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(false.into())
    }
    fn Maximum(&self) -> Result<f64> {
        self.range(2)
    }
    fn Minimum(&self) -> Result<f64> {
        self.range(1)
    }
    fn LargeChange(&self) -> Result<f64> {
        self.range(3)
    }
    fn SmallChange(&self) -> Result<f64> {
        self.range(3)
    }
}

/// WM_GETOBJECT: the answer, when it is a reader that asks.
pub fn answer(h: HWND, w: Win, wp: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if l.0 as i32 != UiaRootObjectId {
        return None;
    }
    ASKED.set(true);
    fresh(w);
    let r: IRawElementProviderSimple = Root { h, w }.into();
    Some(unsafe { UiaReturnRawElementProvider(h, wp, l, &r) })
}
/// The window changed: what was read of it is out of date.
pub fn fresh(w: Win) {
    if ASKED.get() {
        KEPT.with(|k| {
            if let Ok(mut k) = k.try_borrow_mut() {
                k.retain(|x| x.0 != w);
            }
        });
    }
}
/// After each drawing: tells a reader when something else is chosen now, or the chosen one changed.
pub fn changed(h: HWND, w: Win) {
    if !ASKED.get() {
        return;
    }
    fresh(w);
    // under open choices nothing is told: they come first
    if peek(|a| a.in_front(w) && (w == Win::Popup || !a.popup.shown)) != Some(true) || !unsafe { UiaClientsAreListening() }.as_bool() {
        return;
    }
    let Ok(v) = list(w) else { return };
    let i = peek(|a| a.focused(w, &v)).flatten();
    if i.is_none() && w != Win::Popup {
        return;
    }
    let now = i.map_or((w, 0, (None, None)), |i| (w, v[i].id, (v[i].on, v[i].range.map(|r| r[0]))));
    let old = LAST.replace(Some(now));
    if old == Some(now) {
        return;
    }
    let same = old.filter(|o| o.0 == w && o.1 == now.1).map(|o| o.2);
    unsafe {
        let Some(n) = i.map(|i| &v[i]) else {
            // the choices open, none is chosen yet
            let p: IRawElementProviderSimple = Root { h, w }.into();
            let _ = UiaRaiseAutomationEvent(&p, UIA_MenuOpenedEventId);
            return;
        };
        let p: IRawElementProviderSimple = Part { h, w, id: n.id }.into();
        let _ = match (same, n.range, n.on) {
            (None, ..) => UiaRaiseAutomationEvent(&p, UIA_AutomationFocusChangedEventId),
            (Some((_, Some(o))), Some(r), _) => UiaRaiseAutomationPropertyChangedEvent(&p, UIA_RangeValueValuePropertyId, &(o as f64).into(), &(r[0] as f64).into()),
            (Some((Some(o), _)), _, Some(on)) if n.role == Role::Check => UiaRaiseAutomationPropertyChangedEvent(&p, UIA_ToggleToggleStatePropertyId, &(o as i32).into(), &(on as i32).into()),
            (Some((Some(o), _)), _, Some(on)) => UiaRaiseAutomationPropertyChangedEvent(&p, UIA_SelectionItemIsSelectedPropertyId, &o.into(), &on.into()),
            _ => Ok(()),
        };
    }
}
/// A window is hidden: the next time it is announced anew.
pub fn closed() {
    if ASKED.get() {
        LAST.replace(None);
        KEPT.with(|k| k.borrow_mut().clear());
    }
}
pub fn popup_closed(h: HWND) {
    if ASKED.get() {
        closed();
        let p: IRawElementProviderSimple = Root { h, w: Win::Popup }.into();
        unsafe {
            let _ = UiaRaiseAutomationEvent(&p, UIA_MenuClosedEventId);
        }
    }
}
/// The window is about to be destroyed.
pub fn gone_for_good(h: HWND) {
    if ASKED.get() {
        closed();
        unsafe {
            UiaReturnRawElementProvider(h, WPARAM(0), LPARAM(0), None::<&IRawElementProviderSimple>);
        }
    }
}
/// WM_SAY: a reader wants something chosen or done. The number is looked up in what is there now.
pub fn act(w: Win, id: i32, act: bool) {
    fresh(w);
    let Ok(v) = list(w) else { return };
    let Some(n) = v.iter().find(|n| n.id == id) else { return };
    with(|a| match (w, n.is) {
        (Win::Menu, Is::Spot(s)) => a.choose(s, act),
        (Win::Menu, _) => {
            a.menu.active = None;
            a.repaint_menu();
        }
        (Win::Popup, Is::At(i)) if act => a.popup_act(i),
        (Win::Popup, Is::At(i)) => {
            a.popup_choose(i);
            a.repaint_popup();
        }
        (Win::Settings, Is::At(i)) => a.choose_set(i, act),
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cfg::{Layout, Widget, at};
    fn app() -> App {
        let mut a = App::new(HWND::default(), crate::cfg::Loaded { cfg: Default::default(), locked: true, fresh: false }).unwrap();
        a.demo = true;
        a.menu.scale = 1.0;
        a.menu.shown = true;
        a
    }
    #[test]
    fn everything_in_the_menu_has_a_name() {
        for l in Layout::ALL.iter().copied() {
            let mut a = app();
            a.cfg.layout = l;
            a.cfg.widgets = Widget::ALL.to_vec();
            a.cfg.hub = Widget::ALL.to_vec();
            a.cfg.pins = vec![Default::default()];
            a.cfg.add_page("Arbeit");
            for n in ["a", "b", "c", "c"] {
                a.cfg.pins[0].items.push(crate::cfg::Pin { target: format!("C:\\{n}.exe"), name: n.into(), ..Default::default() });
            }
            a.cfg.into_folder(at(0, 1), at(0, 0), "Ordner");
            a.build();
            let v = a.nodes(Win::Menu);
            assert!(v.len() > 5 && v.iter().all(|n| !n.name.trim().is_empty() && n.id > 0 && n.r.w > 0.0), "{l:?} {v:?}");
            // each its own number, also for two of the same name
            let ids: std::collections::HashSet<i32> = v.iter().map(|n| n.id).collect();
            assert_eq!(ids.len(), v.len(), "{l:?}");
            // everything one can choose is told
            for (i, c) in a.menu.cells.iter().enumerate().filter(|(_, c)| crate::menu::selectable(c)) {
                assert!(v.iter().any(|n| n.is == Is::Spot(Spot::Cell(i))), "{l:?} {c:?}");
            }
            // the same thing keeps its number while others come and go
            let old = v.iter().find(|n| n.name == "b" || n.name == "c").unwrap().clone();
            a.cfg.pins[0].items.insert(0, crate::cfg::Pin { target: "C:\\new.exe".into(), name: "new".into(), ..Default::default() });
            a.build();
            assert!(a.nodes(Win::Menu).iter().any(|n| n.id == old.id && n.name == old.name));
        }
    }
    #[test]
    fn the_focus_and_what_it_does() {
        let mut a = app();
        a.build();
        let v = a.nodes(Win::Menu);
        assert_eq!(a.focused(Win::Menu, &v), Some(0));
        a.choose(Spot::Power, false);
        assert_eq!(a.focused(Win::Menu, &v).map(|i| v[i].is), Some(Is::Spot(Spot::Power)));
        assert!(a.popup.items.is_empty());
        a.choose(Spot::Power, true);
        assert!(a.nodes(Win::Popup).is_empty(), "not shown yet");
        a.popup.shown = true;
        let p = a.nodes(Win::Popup);
        assert!(p.len() > 3 && a.focused(Win::Popup, &p).is_none());
        a.choose(Spot::Power, true);
        assert!(a.nodes(Win::Popup).iter().zip(&p).all(|(n, o)| n.name == o.name && n.id != o.id), "an old one hits nothing in a new one");
    }
    #[test]
    fn everything_in_the_settings_has_a_name() {
        let mut a = app();
        for i in 0..crate::settings::pages().len() {
            a.picture_of_page(i, 1064.0, 721.0, 1.0).unwrap();
            let v = a.nodes(Win::Settings);
            assert!(v.len() > 10, "{i}");
            assert!(i != 0 || v.iter().any(|n| n.role == Role::Check && n.on == Some(false)));
            for n in &v {
                assert!(!n.name.trim().is_empty() && !n.name.starts_with(':') && !n.name.ends_with(": "), "{i} {n:?}");
            }
        }
    }
    #[test]
    fn scrolling_does_not_mix_up_the_names() {
        let mut a = app();
        a.cfg.widgets = Widget::ALL.to_vec();
        for i in 0..crate::settings::pages().len() {
            a.picture_of_page(i, 1064.0, 721.0, 1.0).unwrap();
            let v = a.nodes(Win::Settings);
            a.scroll_picture(400.0);
            let w = a.nodes(Win::Settings);
            assert_eq!(v.len(), w.len());
            for (v, w) in v.iter().zip(&w) {
                assert_eq!((v.id, &v.name, v.role, v.on), (w.id, &w.name, w.role, w.on), "{i}");
            }
        }
    }
    #[test]
    fn sliders_and_text_fields() {
        let mut a = app();
        a.picture_of_page(0, 1064.0, 721.0, 1.0).unwrap();
        let v = a.nodes(Win::Settings);
        let n = v.iter().find(|n| n.role == Role::Slider).unwrap();
        assert_eq!(n.range.map(|r| r[0]), Some(a.cfg.rows));
        let Is::At(i) = n.is else { panic!() };
        a.slide_to(i, 9999);
        assert_eq!(a.cfg.rows, n.range.unwrap()[2]);
        // the number stays the same whatever is written or chosen there
        a.picture_of_page(0, 1064.0, 721.0, 1.0).unwrap();
        assert!(a.nodes(Win::Settings).iter().any(|m| m.id == n.id && m.more != n.more));
        let field = |a: &App| a.nodes(Win::Settings).into_iter().find(|n| n.role == Role::Edit).unwrap();
        let old = field(&a);
        a.type_find(tr("Uhr", "Clock"));
        let new = field(&a);
        assert_eq!((old.id, old.name, new.value.as_deref()), (new.id, new.name, Some(tr("Uhr", "Clock"))));
        // the focus goes to a switch: what is typed no longer lands in the field
        let v = a.nodes(Win::Settings);
        let Is::At(i) = v.iter().find(|n| n.role == Role::Check).unwrap().is else { panic!() };
        a.choose_set(i, false);
        assert!(!a.typing() && a.set_focus() == Some(i));
    }
    #[test]
    fn late_wishes_hit_nothing_else() {
        let mut a = app();
        a.cfg.pins = vec![Default::default()];
        a.cfg.power = crate::cfg::PowerDo::Shutdown;
        for i in 0..30 {
            a.cfg.pins[0].items.push(crate::cfg::Pin { target: format!("C:\\{i}.exe"), name: format!("p{i}"), ..Default::default() });
        }
        a.build();
        let v = a.nodes(Win::Menu);
        let (last, power) = (v.iter().find(|n| n.name == "p29").unwrap().id, v.iter().find(|n| n.is == Is::Spot(Spot::Power)).unwrap().id);
        crate::app::put(a);
        ASKED.set(true);
        assert_eq!(list(Win::Menu).unwrap().len(), v.len());
        peek(|a| {
            a.menu.q.insert("p1");
            a.typed();
        });
        act(Win::Menu, last, true);
        peek(|a| {
            assert!(a.fx.is_empty());
            // one that is not there any more is refused, too
            let old = a.menu.active;
            a.choose(Spot::Cell(9999), true);
            assert!(a.menu.active == old && a.fx.is_empty());
            // a hidden menu shuts nothing down
            a.menu.shown = false;
        });
        act(Win::Menu, power, true);
        peek(|a| {
            assert!(a.fx.is_empty() && a.nodes(Win::Menu).is_empty() && a.focused(Win::Menu, &[]).is_none());
            // what a display says changes, the display stays the same
            a.menu.shown = true;
            a.menu.q.clear();
            a.cfg.widgets = vec![Widget::System];
            a.build();
            let one = |a: &App| a.nodes(Win::Menu).into_iter().find(|n| matches!(n.is, Is::Spot(Spot::Cell(i)) if a.menu.cells[i].what == What::Widget(Widget::System))).unwrap();
            let old = one(a);
            a.meter.data.lock().unwrap().cpu = Some(77.0);
            let new = one(a);
            assert!(old.id == new.id && old.more != new.more);
        });
        ASKED.set(false);
        KEPT.with(|k| k.borrow_mut().clear());
    }
}
