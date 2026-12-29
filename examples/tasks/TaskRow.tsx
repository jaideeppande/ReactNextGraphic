import React, { useEffect } from 'react';
import { Animated, Pressable, StyleSheet, Text, View, useAnimatedValue } from 'react-native';
import { colors, priorityColor } from './theme';
import { Task } from './types';

type Props = {
  task: Task;
  onToggle: (id: number) => void;
  onRemove: (id: number) => void;
};

export function TaskRow({ task, onToggle, onRemove }: Props) {
  const appear = useAnimatedValue(0);
  const check = useAnimatedValue(task.done ? 1 : 0);

  useEffect(() => {
    Animated.timing(appear, { toValue: 1, duration: 250, useNativeDriver: true }).start();
  }, []);

  useEffect(() => {
    Animated.spring(check, { toValue: task.done ? 1 : 0, useNativeDriver: true }).start();
  }, [task.done]);

  return (
    <Animated.View
      style={{
        opacity: appear,
        transform: [{ translateY: appear.interpolate({ inputRange: [0, 1], outputRange: [12, 0] }) }],
      }}>
      <Pressable
        testID={`task-${task.id}`}
        onPress={() => onToggle(task.id)}
        onLongPress={() => onRemove(task.id)}
        style={({ pressed }) => [styles.row, pressed && styles.pressed]}>
        <View style={[styles.box, { borderColor: priorityColor(task.priority) }]}>
          <Animated.View
            style={[styles.tick, { backgroundColor: priorityColor(task.priority), transform: [{ scale: check }] }]}
          />
        </View>
        <View style={styles.body}>
          <Text numberOfLines={1} style={[styles.title, task.done && styles.done]}>
            {task.title}
          </Text>
          {task.note && <Text style={styles.note}>{task.note}</Text>}
        </View>
      </Pressable>
    </Animated.View>
  );
}

const styles = StyleSheet.create({
  row: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 14,
    padding: 16,
    borderRadius: 16,
    borderWidth: 1,
    borderColor: colors.border,
    backgroundColor: colors.card,
  },
  pressed: { backgroundColor: colors.cardPressed, transform: [{ scale: 0.98 }] },
  box: {
    width: 24,
    height: 24,
    borderRadius: 8,
    borderWidth: 2,
    alignItems: 'center',
    justifyContent: 'center',
  },
  tick: { width: 12, height: 12, borderRadius: 4 },
  body: { flex: 1, gap: 4 },
  title: { color: colors.text, fontSize: 16, fontWeight: '500' },
  done: { color: colors.muted, textDecorationLine: 'line-through' },
  note: { color: colors.muted, fontSize: 13 },
});
