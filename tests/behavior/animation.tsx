// Animations move the box in the engine: it is hit where it is drawn, and nothing re-renders.
// @test tap:50,150 expect:hits=1 tapText:go wait:600 expect:done expect:renders=3 tap:50,150 expect:hits=1 tap:250,150 expect:hits=2
// @test tapText:go wait:100 tapText:stop wait:600 expect:stopped
// @test tapText:spring wait:3000 expect:done tap:250,150 expect:hits=1
// @test tapText:sequence wait:250 expect:running wait:300 expect:done tap:150,150 expect:hits=1
import React, { useState } from 'react';
import { Animated, Easing, Pressable, Text, View, useAnimatedValue } from 'react-native';

let renders = 0;

export default function App() {
  const x = useAnimatedValue(0);
  const [hits, setHits] = useState(0);
  const [state, setState] = useState('idle');
  renders++;
  const finish = ({ finished }: { finished: boolean }) => setState(finished ? 'done' : 'stopped');
  return (
    <View style={{ flex: 1 }}>
      <View style={{ height: 100, flexDirection: 'row', gap: 10 }}>
        <Pressable onPress={() => Animated.timing(x, { toValue: 200, duration: 500, easing: Easing.inOut(Easing.quad), useNativeDriver: true }).start(finish)}>
          <Text>go</Text>
        </Pressable>
        <Pressable onPress={() => x.stopAnimation()}><Text>stop</Text></Pressable>
        <Pressable onPress={() => Animated.spring(x, { toValue: 200, useNativeDriver: true }).start(finish)}>
          <Text>spring</Text>
        </Pressable>
        <Pressable
          onPress={() => {
            setState('running');
            Animated.sequence([
              Animated.timing(x, { toValue: 200, duration: 200, useNativeDriver: true }),
              Animated.delay(100),
              Animated.timing(x, { toValue: 100, duration: 200, useNativeDriver: true }),
            ]).start(finish);
          }}>
          <Text>sequence</Text>
        </Pressable>
      </View>
      <Animated.View style={{ width: 100, height: 100, transform: [{ translateX: x }] }}>
        <Pressable style={{ flex: 1 }} onPress={() => setHits(hits + 1)}>
          <Text>box</Text>
        </Pressable>
      </Animated.View>
      <Text>hits={hits}</Text>
      <Text>{state}</Text>
      <Text>renders={renders}</Text>
    </View>
  );
}
