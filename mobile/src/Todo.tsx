import React, { useEffect, useImperativeHandle, useMemo, useRef, useState } from 'react';
import {
  ActivityIndicator,
  Alert,
  Keyboard,
  Pressable,
  StyleSheet,
  Text,
  TextInput,
  useWindowDimensions,
  View,
} from 'react-native';
import { deviceStore } from './account';
import {taskAge, type TaskRow} from '../../src/shared/task-list';
import {useTaskFeed} from './TaskViews';
import {TaskEntry, TaskList, waitingHint, type WaitingItem} from './TaskList';
import type { Device, Task } from './device-client';
import { agentName, Icon } from './icons';
import { Button, ErrorMessage, Sheet, useTheme } from './ui';

type Item = { id: string; title: string; done: boolean };
const storageKey = 'personal-todos-v1';

function isItem(value: unknown): value is Item {
  if (!value || typeof value !== 'object') return false;
  const item = value as Partial<Item>;
  return typeof item.id === 'string' && typeof item.title === 'string' && typeof item.done === 'boolean';
}

export type TodoActions = { add(title: string): boolean };

export function Todo({
  actions,
  userId,
  waiting,
  onOpen,
}: {
  userId: string;
  actions?: React.Ref<TodoActions>;
  waiting: WaitingItem[];
  onOpen(host: Device, task: Task): void;
}) {
  const { s, colors } = useTheme();
  const feed = useTaskFeed(waiting,onOpen);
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

  function addTitle(value: string) {
    const title = value.trim();
    if (!latest.current || !title) return false;
    const id =
      Date.now().toString(36) + '-' + Math.random().toString(36).slice(2);
    change(list => [{ id, title, done: false }, ...list]);
    setAdded(n=>n+1);
    return true;
  }

  // A reviewed Geni finding uses this same list and serialized phone writer.
  useImperativeHandle(actions, () => ({ add: addTitle }));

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

  const rows:TaskRow<React.ReactNode>[] = [];
  for (const pending of feed.remaining) {
    const {host,task,request,reply} = pending;
    const name = agentName(task.agent);
    const age = taskAge(task.updatedAt);
    const hint = waitingHint(pending);
    const action = reply ? 'Reply' : 'Open';
    rows.push({id:JSON.stringify([host.device,task.key,request?.id]),kind:'waiting',
      text:[task.title,name,host.name,'Needs input',hint].join(' '),content:
      <View style={styles.waiting}>
        <View style={[styles.circle,styles.mark,{borderColor:colors.wait,borderTopColor:colors.line}]}/>
        <View style={s.grow}>
          <View style={styles.row}>
            <Text style={[s.text,s.grow]}>{task.title}</Text>
            {!!age && <Text style={s.meta}>{age}</Text>}
          </View>
          <Text style={s.secondary} numberOfLines={3}>
            <Text style={{color:colors.wait}}>Needs input</Text> · {hint}
          </Text>
          <Text style={s.meta}>{name} · {host.name}</Text>
        </View>
        <Pressable accessibilityRole="button" accessibilityLabel={(reply?'Reply to ':'Open ')+task.title} style={styles.action}
          onPress={()=>onOpen(host,task)}>
          <Text style={[styles.caption,s.label,{backgroundColor:colors.bg}]}>{action}</Text>
        </Pressable>
      </View>});
  }
  for (const item of items ?? []) {
    rows.push({id:'local/'+item.id,text:item.title+' On this phone',kind:item.done?'resolved':'open',content:
      <TaskEntry title={item.title} done={item.done} start={feed.start}
        detail={item.done?'Resolved · On this phone':'On this phone'}
        press={()=>change(list=>list.map(current=>current.id===item.id?{...current,done:!current.done}:current))}>
        <Pressable accessibilityRole="button" accessibilityLabel={'Options for '+item.title}
          android_ripple={{color:colors.line,borderless:true,radius:22}} style={styles.icon} onPress={()=>setMenu(item)}>
          <Icon name="more" color={colors.ink} size={18}/>
        </Pressable>
      </TaskEntry>});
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
    <TaskList feed={feed} rows={rows} tools={tools} notice={notice} composer={composer} added={added}/>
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
  row:{flexDirection:'row',alignItems:'center',gap:6},
  add:{flexDirection:'row',alignItems:'center',borderRadius:9,borderWidth:1,marginBottom:6},
  field:{minHeight:44,paddingHorizontal:0,paddingVertical:9},
  narrow:{fontSize:14},
  icon:{height:44,width:40,alignItems:'center',justifyContent:'center'},
  action:{minHeight:44,justifyContent:'center',alignItems:'center'},
  caption:{borderRadius:7,paddingVertical:5,paddingHorizontal:9,overflow:'hidden'},
  waiting:{flexDirection:'row',alignItems:'center',gap:10,paddingVertical:8},
  mark:{alignSelf:'flex-start',marginTop:3},
  inlineAction:{alignSelf:'flex-start'},
  circle:{width:16,height:16,borderRadius:8,borderWidth:1.5,alignItems:'center',justifyContent:'center'},
});
