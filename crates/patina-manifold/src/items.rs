//! A player's bag, for the auction house [A6, A9]: taking a stack out of a slot,
//! asking whether a stack fits, and giving one. A stack is the engine's held value,
//! as coins are: what a run takes it holds, and must hand on.
//!
//! - `inventory.take(slot)`: the bag's layout turns the slot's number into a
//!   section and an index (sections in order, balance sections left out:
//!   `containers.layout`, E1); `amounts.lift` takes all of that slot's stack into
//!   the run, or says it is empty (`not-enough`); the stack's kind and count are
//!   the held value's (`held-kind`, E3; `held-value`).
//! - `inventory.has_room_for(stack)`: `containers.room-for` on the bag, for the
//!   stack's kind and count. It only looks.
//! - `inventory.give(stack)`: `amounts.place` into the entity's own container
//!   (merged into stacks of its kind first, then the first free slot). No room
//!   for it is the engine's answer at the call (E2): `BagFull`, the stack still
//!   the run's.
//!
//! A bag is the root container of the player's body. Lifting needs `item.edit` in
//! the mod's `uses`, and the bag's layout must let the mod in.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy};

use crate::glue::{Glue, fill};
use crate::glue_ext::{CallWords, FAIL_HERE, Gives};
use patina_link::codec::VARINT_WRITE;

/// `take(handle, id, slot) -> (there, held, kind, kind_len, count)`.
pub const ITEM_TAKE: &str = "patina.item.take";
/// `(key, len) -> (text, len)`: an item kind's name for players, the engine's verbatim
/// message whose one argument is the kind as an item (each reader sees its name in
/// their language) [C11; screens-text-1].
pub const ITEM_NAME: &str = "patina.item.name";
/// `room(handle, id, held, kind, kind_len, count) -> fits`.
pub const ITEM_ROOM: &str = "patina.item.room";
/// `give(handle, id, held, kind, kind_len, count) -> status`.
pub const ITEM_GIVE: &str = "patina.item.give";

/// Write `v` at `p` as a varint, advancing `p`.
fn varint(b: &mut FnBuilder, p: Local, v: Operand) {
    let next = b.call_fn(VARINT_WRITE, vec![l(p), v], &[ValTy::I32])[0];
    b.assign(p, Expr::Op(l(next)));
}

impl Glue<'_> {
    fn containers_if(&self) -> String {
        format!("manifold:item/containers@{}", self.resolved.version)
    }

    /// The core values of the root container of the entity `(handle, id)`:
    /// `container-ref { host: entity, bag: none, partition: none }`.
    fn root_container(&self, func: &str, handle: Local, id: Local) -> Result<Vec<Operand>, String> {
        let iface = self.containers_if();
        let cref = self.types.param_of(&iface, func, "container")?;
        let (_, host) = self.types.field(&cref, "host")?;
        let entity = self.types.case(&host, "entity")?;
        let host_flat = self.types.flat(&host)?;
        let mut out = fill(vec![i32c(entity as i32), l(handle), l(id)], &host_flat);
        // No bag inside it, no player's partition.
        out.extend([i32c(0), i64c(0), i32c(0), i64c(0), i64c(0)]);
        Ok(out)
    }

    /// [`ITEM_TAKE`].
    pub fn item_take(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.containers_if();
        let (layout, layout_sig) = self.import(m, &iface, "layout")?;
        let ret = self.types.result_of(&iface, "layout")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let ok = ok.ok_or("`containers.layout` gives no layout")?;
        let (sections_off, sections) = self.types.field(&ok, "sections")?;
        let section = self.types.list_element(&sections)?;
        let section_size = self.types.size(&section);
        let (name_off, _) = self.types.field(&section, "name")?;
        let (slots_off, _) = self.types.field(&section, "slots")?;
        let (balance_off, _) = self.types.field(&section, "balance")?;
        let amounts = self.amounts_if();
        let (kind_of, kind_sig) = self.import(m, &amounts, "held-kind")?;
        let kind_ret = self.types.result_of(&amounts, "held-kind")?;
        let (kind_po, _, _) = self.types.result_payload(&kind_ret)?;
        let no_bag = Self::text(m, "the player carries no bag this mod can reach");
        let spent = Self::text(m, "the items were already handed on");

        let mut b = FnBuilder::new(
            ITEM_TAKE,
            vec![ValTy::I64, ValTy::I64, ValTy::I64],
            vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64],
        );
        self.or_block(
            m,
            &mut b,
            crate::block_inventory::BLOCK_TAKE,
            3,
            &[ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64],
        );
        let (handle, id, slot) = (b.param(0), b.param(1), b.param(2));
        let none = vec![i32c(0), i32c(0), i32c(0), i32c(0), i64c(0)];
        // A slot number below zero, or past what an `u32` counts, is no slot.
        let negative = b.bin64(BinOp::LtS, l(slot), i64c(0));
        let huge = b.bin64(BinOp::GtS, l(slot), i64c(i64::from(u32::MAX)));
        let out_of = b.bin32(BinOp::Or, l(negative), l(huge));
        b.if_(l(out_of), |b| b.ret(none.clone()));
        // The bag's layout.
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let mut args = self.root_container("layout", handle, id)?;
        args.push(l(rp));
        self.checked_read(&layout_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: layout,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            b.call_fn(FAIL_HERE, vec![no_bag.0.clone(), no_bag.1.clone()], &[]);
        });
        // The section and the index of slot `slot`, counting the sections in order.
        let list = b.load(MemTy::I32, l(rp), po + sections_off);
        let count = b.load(MemTy::I32, l(rp), po + sections_off + 4);
        let left = b.un(UnOp::Wrap, ValTy::I64, l(slot));
        let left = b.set(ValTy::I32, Expr::Op(l(left)));
        let (name, name_len) = (b.local(ValTy::I32), b.local(ValTy::I32));
        let found = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(count));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Mul, l(i), i32c(section_size as i32));
            let e = b.bin32(BinOp::Add, l(list), l(at));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            let balance = b.load(MemTy::U8, l(e), balance_off);
            let counted = b.un(UnOp::Eqz, ValTy::I32, l(balance));
            b.if_(l(counted), |b| {
                let slots = b.load(MemTy::I32, l(e), slots_off);
                let within = b.bin32(BinOp::LtU, l(left), l(slots));
                b.if_else(
                    l(within),
                    |b| {
                        let p = b.load(MemTy::I32, l(e), name_off);
                        let n = b.load(MemTy::I32, l(e), name_off + 4);
                        b.assign(name, Expr::Op(l(p)));
                        b.assign(name_len, Expr::Op(l(n)));
                        b.assign(found, Expr::Op(i32c(1)));
                        b.emit(Inst::Br(3));
                    },
                    |b| b.assign(left, Expr::Bin(BinOp::Sub, ValTy::I32, l(left), l(slots))),
                );
            });
            b.emit(Inst::Br(0));
        });
        let missing = b.un(UnOp::Eqz, ValTy::I32, l(found));
        b.if_(l(missing), |b| b.ret(none.clone()));
        // The slot as the engine reads it: a postcard `SlotRefWire` of the root
        // container (`HostRefWire::Entity`, no bag, no partition), the section by
        // name, and `SlotAddrWire::Index`.
        let size = b.bin32(BinOp::Add, l(name_len), i32c(48));
        let buf = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(size), i32c(1)],
            &[ValTy::I32],
        )[0];
        let p = b.set(ValTy::I32, Expr::Op(l(buf)));
        varint(&mut b, p, i64c(0));
        varint(&mut b, p, l(handle));
        varint(&mut b, p, l(id));
        b.store(MemTy::U8, l(p), 0, i32c(0));
        b.store(MemTy::U8, l(p), 1, i32c(0));
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(2)));
        let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(name_len));
        varint(&mut b, p, l(n64));
        b.emit(Inst::Copy {
            dst: l(p),
            src: l(name),
            len: l(name_len),
        });
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(name_len)));
        varint(&mut b, p, i64c(0));
        let index = b.un(UnOp::ExtendU, ValTy::I32, l(left));
        varint(&mut b, p, l(index));
        let len = b.bin32(BinOp::Sub, l(p), l(buf));
        // All of the slot's stack, into the run; an empty slot is none.
        let words = CallWords {
            not_permitted: Some(
                "the bag doesn't let this mod take items out of it (its layout's access list)",
            ),
            ..CallWords::default()
        };
        let r = self.amount_call_with(
            m,
            &mut b,
            "lift",
            vec![l(buf), l(len), i32c(0), i32c(0)],
            Gives::Held,
            true,
            &words,
        )?;
        let (status, held) = (r[0], r[1]);
        let empty = b.bin32(BinOp::Ne, l(status), i32c(-1));
        b.if_(l(empty), |b| b.ret(none.clone()));
        // Its kind and its count, as the run holds them.
        let kp = Self::alloc(&mut b, self.types.size(&kind_ret).max(16), 8);
        let args = vec![l(held), l(kp)];
        self.checked_read(&kind_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: kind_of,
            args,
            results: vec![],
        });
        let bad = b.load(MemTy::U8, l(kp), 0);
        b.if_(l(bad), |b| {
            b.call_fn(FAIL_HERE, vec![spent.0.clone(), spent.1.clone()], &[]);
        });
        let kind = b.load(MemTy::I32, l(kp), kind_po);
        let kind_len = b.load(MemTy::I32, l(kp), kind_po + 4);
        let n = self.amount_call(m, &mut b, "held-value", vec![l(held)], Gives::Value, false)?[0];
        b.ret(vec![i32c(1), l(held), l(kind), l(kind_len), l(n)]);
        Ok(b.finish())
    }

    /// [`ITEM_ROOM`]: whether all of the stack fits in the bag now.
    pub fn item_room(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.containers_if();
        let (room, sig) = self.import(m, &iface, "room-for")?;
        let ret = self.types.result_of(&iface, "room-for")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let mut b = FnBuilder::new(
            ITEM_ROOM,
            vec![
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I64,
            ],
            vec![ValTy::I32],
        );
        self.or_block(
            m,
            &mut b,
            crate::block_inventory::BLOCK_ROOM,
            6,
            &[ValTy::I32],
        );
        let (handle, id) = (b.param(0), b.param(1));
        let (kind, kind_len, count) = (b.param(3), b.param(4), b.param(5));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let n = b.un(UnOp::Wrap, ValTy::I64, l(count));
        let mut args = self.root_container("room-for", handle, id)?;
        args.extend([l(kind), l(kind_len), l(n), l(rp)]);
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: room,
            args,
            results: vec![],
        });
        self.refuse_read(&mut b, m, &ret, rp, "the room could not be read")?;
        let placed = b.load(MemTy::I32, l(rp), po);
        let all = b.bin32(BinOp::Eq, l(placed), l(n));
        b.ret(vec![l(all)]);
        Ok(b.finish())
    }

    /// [`ITEM_GIVE`]: the held stack placed in the entity's own container. Its
    /// status is -1 when placed.
    pub fn item_give(&self, m: &mut Module) -> Result<Function, String> {
        let mut b = FnBuilder::new(
            ITEM_GIVE,
            vec![
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I64,
            ],
            vec![ValTy::I32],
        );
        self.or_block(
            m,
            &mut b,
            crate::block_inventory::BLOCK_GIVE,
            6,
            &[ValTy::I32],
        );
        let (handle, id, held) = (b.param(0), b.param(1), b.param(2));
        // `GuestInto::Entity`: the entity's root container.
        let buf = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![i32c(32), i32c(1)],
            &[ValTy::I32],
        )[0];
        let p = b.set(ValTy::I32, Expr::Op(l(buf)));
        varint(&mut b, p, i64c(0));
        varint(&mut b, p, l(handle));
        varint(&mut b, p, l(id));
        let len = b.bin32(BinOp::Sub, l(p), l(buf));
        // No room for it is a status of 0 (`BagFull.full`): the engine refuses it
        // at the call (E2), and the stack is still the run's.
        let words = CallWords {
            no_room: true,
            not_permitted: Some(
                "the bag doesn't let this mod put items in it (its layout's access list)",
            ),
            ..CallWords::default()
        };
        let st = self.amount_call_with(
            m,
            &mut b,
            "place",
            vec![l(held), l(buf), l(len)],
            Gives::Nothing,
            false,
            &words,
        )?;
        b.ret(vec![l(st[0])]);
        Ok(b.finish())
    }
}

impl Glue<'_> {
    /// [`ITEM_NAME`]: `engine.plain` with its `text` an `Item` of the kind's key.
    pub fn item_name_fn(&self, m: &mut Module) -> Result<Function, String> {
        let form = self
            .text_form()
            .ok_or("this engine has no text for each reader (`LocArg`)")?;
        let mut head = patina_ir::text::head(&form.plain, 1);
        head.extend(patina_ir::text::arg_head(&form.plain_arg, form.cases.item));
        let n = head.len() as i32;
        let head = m.data(head);
        let mut b = FnBuilder::new(
            ITEM_NAME,
            vec![ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let (key, len) = (b.param(0), b.param(1));
        let size = b.bin32(BinOp::Add, l(len), i32c(n + 5));
        let buf = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(size), i32c(1)],
            &[ValTy::I32],
        )[0];
        b.emit(Inst::Copy {
            dst: l(buf),
            src: Operand::Data(head),
            len: i32c(n),
        });
        let p = b.bin32(BinOp::Add, l(buf), i32c(n));
        let len64 = b.un(UnOp::ExtendU, ValTy::I32, l(len));
        let p = b.call_fn(
            patina_link::codec::VARINT_WRITE,
            vec![l(p), l(len64)],
            &[ValTy::I32],
        )[0];
        b.emit(Inst::Copy {
            dst: l(p),
            src: l(key),
            len: l(len),
        });
        let end = b.bin32(BinOp::Add, l(p), l(len));
        let total = b.bin32(BinOp::Sub, l(end), l(buf));
        b.ret(vec![l(buf), l(total)]);
        Ok(b.finish())
    }
}
