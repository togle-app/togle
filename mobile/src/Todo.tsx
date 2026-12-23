import React, { useEffect, useImperativeHandle, useMemo, useRef, useState } from 'react';
import {
  ActivityIndicator,
  Alert,
  Clipboard,
  Keyboard,
  Pressable,
  StyleSheet,
  Text,
  TextInput,
  useWindowDimensions,
  View,
} from 'react-native';
import { deviceStore, tokenFor } from './account';
import { config } from './config.generated';
import { taskRequest } from './task-transfer';
import {remoteTaskKey} from '../../src/shared/reach';
import type {TodoItem} from '../../src/shared/todo';
import type {TaskRecord, TaskRow} from '../../src/shared/task-list';
import type {Device,Task} from './device-client';
import {TaskRecordRow, taskTarget, useTaskClock} from './SessionRows';
import {useTaskFeed} from './TaskViews';
import {ReviewActions, ReviewHeading, useCompletion} from './TaskReview';
import {TaskList} from './TaskList';
import {useWork} from './Work';
import {Icon} from './icons';
import {Button, ErrorMessage, Sheet, useTheme} from './ui';

type Item = { id:string; title:string; done:boolean; session?:string };
const storageKey = 'personal-todos-v1';

function isItem(value: unknown): value is Item {
  if (!value || typeof value !== 'object') return false;
  const item = value as Partial<Item>;
  return typeof item.id === 'string' && typeof item.title === 'string' && typeof item.done === 'boolean' &&
    (item.session===undefined || typeof item.session==='string' && item.session.startsWith('remote:'));
}
export type TodoActions = {
  add(title:string):boolean;
  assign(host:Device,task:Task):boolean;
  done(id:string,value:boolean):void;
};

export function Todo({actions,userId,onOpen,active=true,devices=[],connection,onPeek,records=[],onAssignments}:{
  userId:string;
  active?:boolean;
  actions?:React.Ref<TodoActions>;
  devices?:Device[];
  connection?:React.ReactNode;
  onOpen(host:Device,task:Task):void;
  onPeek?(host:Device,task:Task):void;
  records?:TaskRecord[];
  onAssignments?(items:TodoItem[]):void;
}) {
  const {s,colors} = useTheme();
  const feed=useTaskFeed();
  const work=useWork();
  const now=useTaskClock(active);
  const [reading,read] = useState<string>();
  useEffect(()=>{if (!active) read(undefined);},[active]);
  const detail = records.find(row=>row.id===reading);
  const completion=useCompletion(detail && {row:detail,markLocal:done});
  const [added,setAdded] = useState(0);
  const [options,showOptions] = useState(false);
  const { width, fontScale } = useWindowDimensions();
  const narrow = width / fontScale < 360;
  const store = useMemo(() => deviceStore(userId), [userId]);
  const [items, setItems] = useState<Item[]>();
  const [draft, setDraft] = useState('');
  const draftText = useRef('');
  const [menu, setMenu] = useState<Item>();
  const [edit, setEdit] = useState<string>();
  const [error, setError] = useState('');
  const [failedWrite, setFailedWrite] = useState(false);
  const [reload, setReload] = useState(0);
  // Update the visible list synchronously across taps, and serialize the writes behind it.
  const latest = useRef<Item[] | undefined>(undefined);
  const wanted = useRef<Item[] | undefined>(undefined);
  const writing = useRef(false);

  useEffect(() => {
    let active = true;
    store.read<unknown>(storageKey).then(
      value => {
        if (!active) return;
        if (value !== null && !(Array.isArray(value) && value.every(isItem) && new Set(value.map(item => item.id)).size === value.length)) {
          setError('Could not read your tasks on this phone.');
          return;
        }
        latest.current = value ?? [];
        setItems(latest.current);
      },
      () => {
        if (active) setError('Could not read your tasks on this phone.');
      },
    );
    return () => {
      active = false;
      latest.current = undefined;
    };
  }, [store, reload]);

  /**
   * A change is on the screen at the press and written to the phone behind it. Writes go one after the other and the
   * newest list wins. A failed save leaves the edits visible so the next edit or retry can save them all.
   */
  function change(update: (list: Item[]) => Item[]) {
    if (!latest.current) return;
    const next = update(latest.current);
    latest.current = next;
    setItems(next);
    setError('');
    setFailedWrite(false);
    wanted.current = next;
    if (!writing.current) write();
  }

  async function write() {
    writing.current = true;
    try {
      while (wanted.current) {
        const next = wanted.current;
        wanted.current = undefined;
        try {
          await store.write(storageKey, next);
        } catch {
          // A newer snapshot includes this edit. Give it its own write before asking for a retry.
          if (wanted.current) continue;
          setFailedWrite(true);
          setError('Could not save your tasks. Try again.');
        }
      }
    } finally {
      writing.current = false;
    }
  }

  useEffect(()=>{
    onAssignments?.((items ?? []).flatMap((item,line)=>item.session ? [{
      workId:'phone/'+item.id,line,text:item.title,done:item.done,task:item.session,
    }] : []));
  },[items,onAssignments]);

  async function transferTasks() {
    showOptions(false);
    const snapshot = latest.current;
    const unchanged = () => latest.current === snapshot && !writing.current && !failedWrite;
    const retry = () => Alert.alert('Try again', 'Check your account and wait for your tasks to finish saving.');
    if (!snapshot?.length || !unchanged()) return retry();
    try {
      const request = taskRequest(await Clipboard.getString(), config, userId);
      if (!request) {
        Alert.alert('Copy a transfer request first', 'Sign in to the same account in Togle Native. In Tasks, open Task options, then Import phone tasks and copy a new request.');
        return;
      }
      if (!unchanged()) return retry();
      Alert.alert(
        'Copy ' + snapshot.length + (snapshot.length === 1 ? ' personal task?' : ' personal tasks?'),
        'Only continue if Togle Native shows ' + request.code + '. An encrypted copy of your task titles, completion and session links will go on the clipboard. Your list stays here.',
        [
          { text: 'Cancel', style: 'cancel' },
          { text: 'Copy encrypted tasks', onPress: async () => {
            try {
              if (!await tokenFor(userId) || !unchanged()) return retry();
              const encrypted = request.encrypt(snapshot);
              if (!encrypted) {
                Alert.alert('Could not copy tasks', 'The request expired or the list is too large to transfer.');
                return;
              }
              Clipboard.setString(encrypted);
              Alert.alert('Encrypted copy ready', 'Go back to Togle Native and tap Paste encrypted tasks.');
            } catch {
              Alert.alert('Could not copy tasks', 'Copy a new request and try again.');
            }
          } },
        ],
      );
    } catch {
      Alert.alert('Could not read the transfer request', 'Allow pasting from Togle Native and try again.');
    }
  }

  function addTitle(value: string, session?:string) {
    const title = value.trim();
    if (!latest.current || !title) return false;
    const id =
      Date.now().toString(36) + '-' + Math.random().toString(36).slice(2);
    change(list => [{ id, title, done: false, ...(session && {session}) }, ...list]);
    setAdded(n=>n+1);
    return true;
  }
  function done(id:string,value:boolean) {
    change(list=>list.map(item=>item.id===id ? {...item,done:value} : item));
  }
  // Linking on a phone is explicit, just like saving a new personal task.
  useImperativeHandle(actions,()=>({add:addTitle,done,assign:(host,task)=>{
    const key = remoteTaskKey(host.device,task.key);
    if (latest.current?.some(item=>item.session===key)) return true;
    return addTitle(task.title,key);
  }}));

  function add() {
    if (!addTitle(draftText.current)) return;
    draftText.current = '';
    setDraft('');
    Keyboard.dismiss();
  }

  function closeMenu() {
    setMenu(undefined);
    setEdit(undefined);
  }

  function editItem() {
    const title = edit?.trim();
    if (!items || !menu || !title) return;
    change(list => list.map(item => (item.id === menu.id ? { ...item, title } : item)));
    closeMenu();
  }

  function open(row:TaskRecord) {
    Keyboard.dismiss();
    const target=taskTarget(row,devices);
    if (target) onOpen(target.host,target.task);
    else read(row.id);
  }
  const destination=work?.destination;
  const followed=useRef<typeof destination>(undefined);
  useEffect(()=>{
    if (!active || destination?.page!=='tasks' || !destination.workId || followed.current===destination) return;
    const row=records.find(item=>item.item.workId===destination.workId || item.item.task===destination.workId);
    if (row) {followed.current=destination;open(row);}
  });
  const rows:TaskRow<React.ReactNode>[] = records.map(row=>{
    const target=taskTarget(row,devices);
    const local=row.item.workId?.startsWith('phone/') && items?.find(item=>'phone/'+item.id===row.item.workId);
    return {...row,content:<TaskRecordRow row={row} active={active} now={now} open={()=>open(row)}
      options={local ? ()=>setMenu(local) : undefined}
      preview={target && onPeek ? ()=>onPeek(target.host,target.task) : undefined}/>};
  });
  for (const [line,item] of (items ?? []).entries()) {
    if (item.session) continue;
    const row:TaskRecord = {id:'local/'+item.id,item:{line,text:item.title,done:item.done},
      changed:0,kind:item.done?'resolved':'open',text:item.title+' On this phone',summary:'',label:item.done?'Done':'To do'};
    rows.push({...row,content:<TaskRecordRow row={row} active={active} now={now}
      open={()=>setMenu(item)} options={()=>setMenu(item)}
      toggle={()=>change(list=>list.map(current=>current.id===item.id?{...current,done:!current.done}:current))}/>});
  }
  const composer = <View style={[styles.add,{borderColor:colors.line,backgroundColor:colors.surface}]}>
    <Pressable accessibilityRole="button" accessibilityLabel="Task options" accessibilityState={{expanded:options}}
      style={styles.icon} onPress={()=>{Keyboard.dismiss();showOptions(true);}}>
      <Icon name="plus" color={colors.muted} size={18}/>
    </Pressable>
    <TextInput accessibilityLabel="Add a task" testID="todo-draft" maxLength={240}
      style={[s.text,styles.field,s.grow,narrow && styles.narrow]} placeholder="Add a task" placeholderTextColor={colors.muted}
      value={draft} onChangeText={value=>{draftText.current=value;setDraft(value);}} returnKeyType="done" onSubmitEditing={add}/>
    <Pressable accessibilityRole="button" accessibilityLabel="Add" accessibilityState={{disabled:!items || !draft.trim()}}
      disabled={!items || !draft.trim()} onPress={add} style={styles.icon}>
      <Icon name="arrowUp" color={items && draft.trim()?colors.accent:colors.muted} size={18}/>
    </Pressable>
  </View>;
  const tools = !!items?.length && (
            <Button
              title="Clear list"
              link
              onPress={() => {
                showOptions(false);
                Alert.alert(
                  'Clear local tasks?',
                  'This removes all local tasks saved on this phone.',
                  [
                    { text: 'Cancel', style: 'cancel' },
                    {
                      text: 'Clear list',
                      style: 'destructive',
                      onPress: () => change(() => []),
                    },
                  ],
                );
              }}
            />
  );
  const notice = <>
        {connection}
        <ErrorMessage message={error} />
        {!!failedWrite && (
          <Button
            title="Retry save"
            onPress={() => change(list => list)}
            style={styles.inlineAction}
          />
        )}
        {!items && !error && (
          <ActivityIndicator
            color={colors.accent}
            accessibilityLabel="Loading local tasks"
          />
        )}
        {!items && !!error && (
          <Button
            title="Try again"
            onPress={() => {
              setError('');
              setReload(value => value + 1);
            }}
          />
        )}
  </>;
  return <>
    <TaskList feed={feed} rows={rows} notice={notice} composer={composer} added={added} active={active}/>
    {active && detail && <Sheet onClose={()=>read(undefined)}>
      <ReviewHeading row={detail} active={active}/>
      {!!detail.link && <Text style={s.secondary}>This session is unavailable. Your task is still here.</Text>}
      <ReviewActions row={detail} completion={completion}/>
      {!detail.link && !detail.item.done && feed.start && <Button title="Start with an agent" onPress={()=>{
        read(undefined);feed.start?.(detail.item.text);
      }}/>}
      <Button link title="Close" onPress={()=>read(undefined)}/>
    </Sheet>}
    <Sheet open={options} onClose={()=>showOptions(false)}>
      <Text style={s.h2}>Task options</Text>
      {!!feed.start && <Button title="Start with an agent" onPress={()=>{
        showOptions(false);
        feed.start?.(draft.trim());
      }}/>}
      <Button title="Schedule a task" onPress={()=>{
        showOptions(false);
        feed.schedule(draft.trim());
      }}/>
      {!!items?.length && <Button title="Transfer to Togle Native" onPress={transferTasks}/>}
      {tools}
      <Button title="Cancel" link onPress={()=>showOptions(false)}/>
    </Sheet>
      <Sheet open={!!menu} onClose={closeMenu}>
        {menu && (
          <>
            <Text accessibilityRole="header" style={s.h2}>
              {edit === undefined ? menu.title : 'Edit task'}
            </Text>
            {edit === undefined ? (
              <>
                <Button title={menu.done?'Reopen task':'Mark as done'} primary={!menu.done} onPress={()=>{
                  done(menu.id,!menu.done);closeMenu();
                }}/>
                {!menu.done && !menu.session && feed.start && <Button title="Start with an agent" onPress={()=>{
                  closeMenu();feed.start?.(menu.title);
                }}/>}
                <Button
                  title="Edit task"
                  onPress={() => setEdit(menu.title)}
                />
                <Button
                  title="Remove task"
                  danger
                  onPress={() => {
                    if (!items) return;
                    Alert.alert('Remove this task?', menu.title, [
                      { text: 'Cancel', style: 'cancel' },
                      {
                        text: 'Remove',
                        style: 'destructive',
                        onPress: () => {
                          change(list => list.filter(item => item.id !== menu.id));
                          closeMenu();
                        },
                      },
                    ]);
                  }}
                />
              </>
            ) : (
              <>
                <TextInput
                  accessibilityLabel="Task title"
                  testID="todo-edit"
                  maxLength={240}
                  autoFocus
                  style={s.field}
                  value={edit}
                  onChangeText={setEdit}
                  returnKeyType="done"
                  onSubmitEditing={editItem}
                />
                <Button
                  title="Save"
                  primary
                  onPress={editItem}
                  disabled={!edit.trim()}
                />
              </>
            )}
            <Button title="Cancel" link onPress={closeMenu} />
          </>
        )}
      </Sheet>
  </>;
}

const styles = StyleSheet.create({
  add:{flexDirection:'row',alignItems:'center',borderRadius:9,borderWidth:1,marginBottom:6},
  field:{minHeight:44,paddingHorizontal:0,paddingVertical:9},
  narrow:{fontSize:14},
  icon:{height:44,width:40,alignItems:'center',justifyContent:'center'},
  inlineAction:{alignSelf:'flex-start'},
});
